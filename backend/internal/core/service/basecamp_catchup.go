package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

const (
	defaultCatchupLookback   = 7 * 24 * time.Hour
	catchupActivityMaxAge    = 30 * 24 * time.Hour
	catchupCommentPagesLimit = 20
	catchupRunTimeout        = 5 * time.Minute
)

// BasecampCatchupService runs read-only daily Basecamp catch-ups per space,
// persisting the deduplicated, classified, urgency-sorted awaiting list.
type BasecampCatchupService struct {
	repo       *repository.BasecampCatchupRepository
	bcRepo     *repository.BasecampRepository
	sourceRepo *repository.SpaceSourceRepository
	basecamp   *BasecampService
	now        func() time.Time
}

func NewBasecampCatchupService(
	repo *repository.BasecampCatchupRepository,
	bcRepo *repository.BasecampRepository,
	sourceRepo *repository.SpaceSourceRepository,
	basecamp *BasecampService,
) *BasecampCatchupService {
	return &BasecampCatchupService{
		repo:       repo,
		bcRepo:     bcRepo,
		sourceRepo: sourceRepo,
		basecamp:   basecamp,
		now:        func() time.Time { return time.Now().UTC() },
	}
}

func (s *BasecampCatchupService) WithClock(now func() time.Time) *BasecampCatchupService {
	s.now = now
	return s
}

// MorningTick runs unattended once per business morning (at or after BriefHour
// in each space's timezone) for every space with linked Basecamp projects or sources.
func (s *BasecampCatchupService) MorningTick() error {
	now := s.now()
	spaces, err := s.repo.SpacesWithBasecamp()
	if err != nil {
		return err
	}
	var firstErr error
	for _, sp := range spaces {
		loc := domain.BriefLocation(sp.Timezone)
		day, due := domain.BriefDue(now, loc)
		if !due {
			continue
		}
		existing, err := s.repo.FindCatchup(sp.SpaceID, day)
		if err != nil {
			lg.Warn("basecamp catchup lookup " + sp.SpaceID + ": " + err.Error())
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		if existing != nil {
			continue
		}
		ctx, cancel := context.WithTimeout(context.Background(), catchupRunTimeout)
		_, err = s.buildAndPersist(ctx, sp, day, loc, now, false)
		cancel()
		if err != nil {
			lg.Warn("basecamp catchup build " + sp.SpaceID + ": " + err.Error())
			if firstErr == nil {
				firstErr = err
			}
		}
	}
	return firstErr
}

// GetSpaceCatchup returns the persisted catch-up view for a space and day
// ("" defaults to today in the space's timezone). Returns nil when not built yet.
func (s *BasecampCatchupService) GetSpaceCatchup(spaceID, day string) (*domain.BasecampCatchupView, error) {
	sp, err := s.repo.SpaceInfo(spaceID)
	if err != nil {
		return nil, err
	}
	d, err := s.catchupDay(sp.Timezone, day)
	if err != nil {
		return nil, err
	}
	row, err := s.repo.FindCatchup(spaceID, d)
	if err != nil || row == nil {
		return nil, err
	}
	return viewFromCatchupRow(row, sp.SpaceName)
}

// RunSpaceCatchup executes a read-only catch-up for a space and persists today's list.
// When refresh is false and today's snapshot already exists, it returns the persisted snapshot.
func (s *BasecampCatchupService) RunSpaceCatchup(ctx context.Context, spaceID string, refresh bool) (*domain.BasecampCatchupView, error) {
	sp, err := s.repo.SpaceInfo(spaceID)
	if err != nil {
		return nil, err
	}
	now := s.now()
	loc := domain.BriefLocation(sp.Timezone)
	day := domain.DayOf(now, loc)
	if !refresh {
		if existing, err := s.repo.FindCatchup(spaceID, day); err != nil {
			return nil, err
		} else if existing != nil {
			return viewFromCatchupRow(existing, sp.SpaceName)
		}
	}
	return s.buildAndPersist(ctx, *sp, day, loc, now, true)
}

func (s *BasecampCatchupService) catchupDay(tz, day string) (time.Time, error) {
	if strings.TrimSpace(day) != "" {
		d, err := time.Parse("2006-01-02", strings.TrimSpace(day))
		if err != nil {
			return time.Time{}, ErrBadBriefDay
		}
		return d, nil
	}
	return domain.DayOf(s.now(), domain.BriefLocation(tz)), nil
}

func (s *BasecampCatchupService) buildAndPersist(
	ctx context.Context,
	sp repository.CatchupSpace,
	day time.Time,
	loc *time.Location,
	now time.Time,
	overwrite bool,
) (*domain.BasecampCatchupView, error) {
	startedAt := now.UTC()
	projects, err := s.repo.SpaceProjects(sp.SpaceID)
	if err != nil {
		return nil, err
	}
	sources, err := s.repo.SpaceBasecampSources(sp.SpaceID)
	if err != nil {
		return nil, err
	}

	projectIDs, projByID := collectSpaceProjects(projects, sources)
	syncSince := resolveCatchupSyncSince(sources, startedAt)

	var errs []string
	apiClean := false
	var inputs []domain.BasecampCatchupThreadInput
	var teamActivity []domain.BasecampCatchupTeamActivity

	// Strictly read-only towards Basecamp: only GET requests via basecamp.readCatchupContext.
	if s.basecamp != nil && s.basecamp.Configured() && len(projectIDs) > 0 {
		if _, err := s.bcRepo.Connection(sp.OrgID); err == nil {
			var apiErr error
			inputs, teamActivity, apiClean, errs, apiErr = s.basecamp.readCatchupContext(
				ctx, s.repo, sp.OrgID, sp.SpaceID, projectIDs, projByID, syncSince, startedAt,
			)
			if apiErr != nil {
				errs = append(errs, apiErr.Error())
				apiClean = false
			}
		}
	}

	if len(inputs) == 0 && len(projectIDs) > 0 {
		dbInputs, dbErr := s.buildInputsFromDB(sp.OrgID, sp.SpaceID, projectIDs, projByID)
		if dbErr != nil {
			return nil, dbErr
		}
		inputs = dbInputs
	}

	summary, items := domain.ClassifyBasecampCatchup(inputs, teamActivity, day, loc)
	if len(errs) > 0 {
		summary.Errors = errs
	}

	summaryRaw, err := json.Marshal(summary)
	if err != nil {
		return nil, err
	}
	itemsRaw, err := json.Marshal(items)
	if err != nil {
		return nil, err
	}

	row := &domain.BasecampCatchup{
		OrgID:       sp.OrgID,
		SpaceID:     sp.SpaceID,
		Day:         day,
		BuiltAt:     startedAt,
		SyncSince:   &syncSince,
		SummaryJSON: summaryRaw,
		ItemsJSON:   itemsRaw,
	}

	if overwrite {
		if err := s.repo.UpsertCatchup(row); err != nil {
			return nil, err
		}
	} else {
		inserted, err := s.repo.InsertCatchupIfMissing(row)
		if err != nil {
			return nil, err
		}
		if !inserted {
			if existing, err := s.repo.FindCatchup(sp.SpaceID, day); err == nil && existing != nil {
				return viewFromCatchupRow(existing, sp.SpaceName)
			}
		}
	}

	// Only advance Basecamp source cursors after a clean full read.
	if apiClean && s.sourceRepo != nil {
		for _, src := range sources {
			if _, err := s.sourceRepo.MarkSynced(sp.SpaceID, src.ID, startedAt); err != nil {
				lg.Warn("basecamp catchup sync cursor " + src.ID + ": " + err.Error())
			}
		}
	}

	return &domain.BasecampCatchupView{
		ID:        row.ID,
		OrgID:     sp.OrgID,
		SpaceID:   sp.SpaceID,
		SpaceName: sp.SpaceName,
		Day:       domain.DayString(day),
		BuiltAt:   row.BuiltAt,
		SyncSince: row.SyncSince,
		Summary:   summary,
		Items:     items,
	}, nil
}

func (s *BasecampCatchupService) buildInputsFromDB(
	orgID, spaceID string,
	projectIDs []int64,
	projByID map[int64]domain.BasecampProject,
) ([]domain.BasecampCatchupThreadInput, error) {
	threads, err := s.repo.SpaceThreads(orgID, projectIDs)
	if err != nil {
		return nil, err
	}
	people, teams, err := s.repo.PeopleMap(orgID)
	if err != nil {
		return nil, err
	}
	memberNames, err := s.repo.MemberNames(orgID)
	if err != nil {
		return nil, err
	}
	recIDs := make([]int64, 0, len(threads))
	for _, th := range threads {
		if th.AwaitingReply && !th.Closed {
			recIDs = append(recIDs, th.RecordingID)
		}
	}
	links, err := s.repo.LinksForRecordings(orgID, recIDs)
	if err != nil {
		return nil, err
	}

	var out []domain.BasecampCatchupThreadInput
	for _, th := range threads {
		if !th.AwaitingReply || th.Closed {
			continue
		}
		p := projByID[th.ProjectID]
		lastExt := th.LastExternalOut()
		if bp, ok := people[th.LastExternalPersonID]; ok {
			lastExt.External, lastExt.Team = domain.BasecampPersonSide(lastExt.Client || bp.Client, lastExt.Matched, bp.CompanyID, teams)
		} else {
			lastExt.External, lastExt.Team = domain.BasecampPersonSide(lastExt.Client, lastExt.Matched, 0, teams)
		}
		lk := links[th.RecordingID]
		out = append(out, domain.BasecampCatchupThreadInput{
			OrgID:                   orgID,
			SpaceID:                 spaceID,
			ProjectID:               th.ProjectID,
			ProjectName:             p.Name,
			RecordingID:             th.RecordingID,
			Type:                    th.Type,
			Title:                   th.Title,
			AppURL:                  domain.SafeBasecampURL(th.AppURL),
			Closed:                  th.Closed,
			FallbackLastExternal:    &lastExt,
			FallbackLastTeamReplyAt: th.LastTeamReplyAt,
			FallbackLastTeamReplyBy: memberNames[th.LastTeamReplyByID],
			TaskID:                  lk.TaskID,
			TaskRef:                 lk.TaskRef,
			TaskAssigneeID:          lk.AssigneeID,
			TaskAssigneeName:        lk.AssigneeName,
			LinkedByID:              p.LinkedByID,
			LinkedByName:            memberNames[p.LinkedByID],
		})
	}
	return out, nil
}

var reBasecampProjectRef = regexp.MustCompile(`/(?:projects|buckets)/(\d+)`)

func collectSpaceProjects(projects []domain.BasecampProject, sources []domain.SpaceSource) ([]int64, map[int64]domain.BasecampProject) {
	byID := make(map[int64]domain.BasecampProject, len(projects))
	var ids []int64
	seen := map[int64]bool{}
	for _, p := range projects {
		byID[p.ProjectID] = p
		if !seen[p.ProjectID] {
			seen[p.ProjectID] = true
			ids = append(ids, p.ProjectID)
		}
	}
	for _, src := range sources {
		if id := parseBasecampProjectRef(src.Ref); id != 0 && !seen[id] {
			seen[id] = true
			ids = append(ids, id)
			byID[id] = domain.BasecampProject{ProjectID: id, Name: src.Note, AppURL: src.Ref}
		}
	}
	sort.Slice(ids, func(i, j int) bool { return ids[i] < ids[j] })
	return ids, byID
}

func parseBasecampProjectRef(ref string) int64 {
	ref = strings.TrimSpace(ref)
	if id, err := strconv.ParseInt(ref, 10, 64); err == nil && id > 0 {
		return id
	}
	if m := reBasecampProjectRef.FindStringSubmatch(ref); m != nil {
		id, _ := strconv.ParseInt(m[1], 10, 64)
		return id
	}
	return 0
}

func resolveCatchupSyncSince(sources []domain.SpaceSource, now time.Time) time.Time {
	var oldest *time.Time
	for _, src := range sources {
		if src.LastSyncAt == nil {
			continue
		}
		if oldest == nil || src.LastSyncAt.Before(*oldest) {
			t := src.LastSyncAt.UTC()
			oldest = &t
		}
	}
	if oldest == nil {
		return now.Add(-defaultCatchupLookback)
	}
	minAllowed := now.Add(-domain.BasecampBackfillMaxAge)
	if oldest.Before(minAllowed) {
		return minAllowed
	}
	return *oldest
}

func viewFromCatchupRow(row *domain.BasecampCatchup, spaceName string) (*domain.BasecampCatchupView, error) {
	var summary domain.BasecampCatchupSummary
	if err := json.Unmarshal(row.SummaryJSON, &summary); err != nil {
		return nil, err
	}
	var items []domain.BasecampCatchupItem
	if err := json.Unmarshal(row.ItemsJSON, &items); err != nil {
		return nil, err
	}
	if items == nil {
		items = []domain.BasecampCatchupItem{}
	}
	return &domain.BasecampCatchupView{
		ID:        row.ID,
		OrgID:     row.OrgID,
		SpaceID:   row.SpaceID,
		SpaceName: spaceName,
		Day:       domain.DayString(row.Day),
		BuiltAt:   row.BuiltAt,
		SyncSince: row.SyncSince,
		Summary:   summary,
		Items:     items,
	}, nil
}

// readCatchupContext performs strictly read-only GET requests to Basecamp to sync
// recent recordings, read full candidate threads (comments + recording metadata),
// and collect recent team recordings/comments for cross-thread reply detection.
func (s *BasecampService) readCatchupContext(
	ctx context.Context,
	catchupRepo *repository.BasecampCatchupRepository,
	orgID, spaceID string,
	spaceProjectIDs []int64,
	spaceProjByID map[int64]domain.BasecampProject,
	syncSince, now time.Time,
) ([]domain.BasecampCatchupThreadInput, []domain.BasecampCatchupTeamActivity, bool, []string, error) {
	rep, err := s.Backfill(ctx, orgID, syncSince, backfillOptions{
		apply:      true,
		syncPeople: true,
		types:      domain.BasecampBackfillTypes,
	})
	if err != nil {
		return nil, nil, false, nil, err
	}
	apiClean := len(rep.Errors) == 0
	var errs []string
	for _, e := range rep.Errors {
		errs = append(errs, fmt.Sprintf("project %d %s: %s", e.ProjectID, e.Type, e.Error))
	}

	conn, _, err := s.accessToken(orgID)
	if err != nil {
		return nil, nil, false, errs, err
	}

	threads, err := catchupRepo.SpaceThreads(orgID, spaceProjectIDs)
	if err != nil {
		return nil, nil, false, errs, err
	}
	orgProjects, err := catchupRepo.OrgProjects(orgID)
	if err != nil {
		return nil, nil, false, errs, err
	}
	people, teams, err := catchupRepo.PeopleMap(orgID)
	if err != nil {
		return nil, nil, false, errs, err
	}
	memberNames, err := catchupRepo.MemberNames(orgID)
	if err != nil {
		return nil, nil, false, errs, err
	}

	// Collect candidate threads (still awaiting reply and not closed) plus earliest timestamp
	// so cross-thread activity scans cover the unanswered window.
	var candidates []domain.BasecampThread
	activitySince := syncSince
	minActivity := now.Add(-catchupActivityMaxAge)
	recIDs := make([]int64, 0, len(threads))
	for _, th := range threads {
		if !th.AwaitingReply || th.Closed {
			continue
		}
		candidates = append(candidates, th)
		recIDs = append(recIDs, th.RecordingID)
		if th.LastExternalAt != nil && th.LastExternalAt.Before(activitySince) {
			activitySince = *th.LastExternalAt
		}
	}
	if activitySince.Before(minActivity) {
		activitySince = minActivity
	}

	links, err := catchupRepo.LinksForRecordings(orgID, recIDs)
	if err != nil {
		return nil, nil, false, errs, err
	}

	// Read full recording + all comments for each candidate thread (GET only).
	inputs := make([]domain.BasecampCatchupThreadInput, 0, len(candidates))
	outboundTargets := map[[2]int64]string{} // [projectID, recordingID] -> AppURL

	for _, th := range candidates {
		p := spaceProjByID[th.ProjectID]
		recDetail, recErr := s.fetchRecordingDetail(ctx, conn, th.ProjectID, th.RecordingID, th.Type)
		if recErr != nil && !errors.Is(recErr, gorm.ErrRecordNotFound) {
			apiClean = false
			errs = append(errs, fmt.Sprintf("recording %d: %v", th.RecordingID, recErr))
		}
		comments, comErr := s.fetchThreadComments(ctx, conn, th.ProjectID, th.RecordingID)
		if comErr != nil && !errors.Is(comErr, gorm.ErrRecordNotFound) {
			apiClean = false
			errs = append(errs, fmt.Sprintf("comments %d: %v", th.RecordingID, comErr))
		}

		// Reconcile closed to-dos or missed team comments found during the full read.
		closed := th.Closed
		if errors.Is(recErr, gorm.ErrRecordNotFound) {
			closed = true
		} else if recDetail != nil && (recDetail.Completed || (recDetail.Status != "" && recDetail.Status != "active")) {
			closed = true
		}
		if closed != th.Closed {
			_, _ = s.repo.ApplyToThread(domain.BasecampThreadWrite{
				OrgID: orgID, RecordingID: th.RecordingID, ProjectID: th.ProjectID,
				At: now, Closed: &closed,
			})
		}

		entries := make([]domain.BasecampCatchupEntry, 0, len(comments)+1)
		if recDetail != nil {
			bodyHTML := recDetail.Description
			if bodyHTML == "" {
				bodyHTML = recDetail.Content
			}
			if recDetail.Creator != nil && recDetail.Creator.ID != 0 && strings.TrimSpace(bodyHTML) != "" {
				author := s.catchupPersonFromWire(orgID, *recDetail.Creator, people, teams, memberNames)
				entries = append(entries, domain.BasecampCatchupEntry{
					ID:          recDetail.ID,
					CreatedAt:   recDetail.CreatedAt.UTC(),
					Author:      author,
					ContentHTML: bodyHTML,
					AppURL:      domain.SafeBasecampURL(recDetail.AppURL),
					Mentions:    s.catchupMentionsFromHTML(orgID, bodyHTML, people, teams, memberNames),
				})
			}
		}

		for _, c := range comments {
			var author domain.BasecampCatchupPerson
			if c.Creator != nil {
				author = s.catchupPersonFromWire(orgID, *c.Creator, people, teams, memberNames)
			}
			mentions := s.catchupMentionsFromHTML(orgID, c.Content, people, teams, memberNames)
			entries = append(entries, domain.BasecampCatchupEntry{
				ID:          c.ID,
				CreatedAt:   c.CreatedAt.UTC(),
				Author:      author,
				ContentHTML: c.Content,
				AppURL:      domain.SafeBasecampURL(c.AppURL),
				Mentions:    mentions,
			})
			for _, u := range domain.BasecampURLsIn(c.Content) {
				if _, proj, rec, uerr := domain.ParseBasecampRecordingURL(u); uerr == nil && rec != th.RecordingID {
					outboundTargets[[2]int64{proj, rec}] = u
				}
			}
		}

		if len(entries) == 0 && th.LastExternalAt != nil {
			// Preserve fallback excerpt if Basecamp returned no comments/creator body.
			lastExt := th.LastExternalOut()
			if bp, ok := people[th.LastExternalPersonID]; ok {
				lastExt.External, lastExt.Team = domain.BasecampPersonSide(lastExt.Client || bp.Client, lastExt.Matched, bp.CompanyID, teams)
			}
			entries = append(entries, domain.BasecampCatchupEntry{
				CreatedAt: *th.LastExternalAt,
				Author: domain.BasecampCatchupPerson{
					PersonID: lastExt.PersonID,
					Name:     lastExt.Name,
					Client:   lastExt.Client,
					Matched:  lastExt.Matched,
					External: lastExt.External,
					Team:     lastExt.Team,
				},
				Text: lastExt.Excerpt,
			})
		}

		var listNames []string
		var dueOn string
		var assignees []domain.BasecampCatchupPerson
		title := th.Title
		appURL := domain.SafeBasecampURL(th.AppURL)
		if recDetail != nil {
			if recDetail.Title != "" {
				title = recDetail.Title
			}
			if u := domain.SafeBasecampURL(recDetail.AppURL); u != "" {
				appURL = u
			}
			dueOn = strings.TrimSpace(recDetail.DueOn)
			if recDetail.Parent != nil && recDetail.Parent.Title != "" {
				listNames = append(listNames, recDetail.Parent.Title)
			}
			for _, a := range recDetail.Assignees {
				assignees = append(assignees, s.catchupPersonFromWire(orgID, a, people, teams, memberNames))
			}
		}

		lk := links[th.RecordingID]
		inputs = append(inputs, domain.BasecampCatchupThreadInput{
			OrgID:            orgID,
			SpaceID:          spaceID,
			ProjectID:        th.ProjectID,
			ProjectName:      p.Name,
			ListNames:        listNames,
			RecordingID:      th.RecordingID,
			Type:             th.Type,
			Title:            title,
			AppURL:           appURL,
			DueOn:            dueOn,
			Closed:           closed,
			Assignees:        assignees,
			Entries:          entries,
			TaskID:           lk.TaskID,
			TaskRef:          lk.TaskRef,
			TaskAssigneeID:   lk.AssigneeID,
			TaskAssigneeName: lk.AssigneeName,
			LinkedByID:       p.LinkedByID,
			LinkedByName:     memberNames[p.LinkedByID],
		})
	}

	// Scan recent team comments and messages across org projects for cross-thread answers.
	var teamActivity []domain.BasecampCatchupTeamActivity
	for _, op := range orgProjects {
		for _, typ := range []string{"Comment", "Message"} {
			recs, _, listErr := s.listRecordings(ctx, conn, op.ProjectID, typ, activitySince)
			if listErr != nil {
				apiClean = false
				errs = append(errs, fmt.Sprintf("project %d %s: %v", op.ProjectID, typ, listErr))
				continue
			}
			for _, r := range recs {
				if r.Creator == nil || r.Creator.ID == 0 || r.Bucket.ID != op.ProjectID {
					continue
				}
				author := s.catchupPersonFromWire(orgID, *r.Creator, people, teams, memberNames)
				if !author.Team {
					continue
				}
				tid, ttitle, turl, _, ok := r.Thread()
				if !ok {
					continue
				}
				teamActivity = append(teamActivity, domain.BasecampCatchupTeamActivity{
					RecordingID: r.ID,
					ThreadID:    tid,
					ThreadTitle: ttitle,
					ThreadURL:   domain.SafeBasecampURL(turl),
					CommentURL:  domain.SafeBasecampURL(r.AppURL),
					Author:      author,
					CreatedAt:   r.CreatedAt.UTC(),
					ContentHTML: r.Text(),
				})
			}
		}
	}

	// Also fetch comments for any outbound Basecamp thread URLs cited by clients so
	// outbound cross-thread replies work even if that target thread lives in another list.
	alreadyLoaded := map[int64]bool{}
	for _, in := range inputs {
		alreadyLoaded[in.RecordingID] = true
	}
	for key, rawURL := range outboundTargets {
		if alreadyLoaded[key[1]] {
			continue
		}
		alreadyLoaded[key[1]] = true
		comments, comErr := s.fetchThreadComments(ctx, conn, key[0], key[1])
		if comErr != nil {
			continue
		}
		var targetEntries []domain.BasecampCatchupEntry
		for _, c := range comments {
			if c.Creator == nil {
				continue
			}
			author := s.catchupPersonFromWire(orgID, *c.Creator, people, teams, memberNames)
			targetEntries = append(targetEntries, domain.BasecampCatchupEntry{
				ID:          c.ID,
				CreatedAt:   c.CreatedAt.UTC(),
				Author:      author,
				ContentHTML: c.Content,
				AppURL:      domain.SafeBasecampURL(c.AppURL),
			})
		}
		if len(targetEntries) > 0 {
			inputs = append(inputs, domain.BasecampCatchupThreadInput{
				OrgID:       orgID,
				SpaceID:     spaceID,
				ProjectID:   key[0],
				RecordingID: key[1],
				AppURL:      rawURL,
				Closed:      true, // Only used as cross-thread target; do not list as a pending candidate.
				Entries:     targetEntries,
			})
		}
	}

	// Remove helper-only closed target entries we appended just for outbound cross-thread resolution.
	filteredInputs := make([]domain.BasecampCatchupThreadInput, 0, len(candidates))
	for _, in := range inputs {
		if isCandidateInList(in.RecordingID, candidates) {
			filteredInputs = append(filteredInputs, in)
		}
	}
	// If an outbound target had a team reply, turn its team entries into inbound teamActivity
	// pointing back to any candidate thread that linked it, OR keep both in a dedicated pass:
	// Wait: ClassifyBasecampCatchup checks outbound links against `threads`, so we want outbound
	// targets available OR converted into teamActivity! Converting outbound target replies into
	// teamActivity linked to the citing candidate makes filteredInputs contain ONLY space candidates.
	for _, in := range inputs {
		if isCandidateInList(in.RecordingID, candidates) {
			continue
		}
		for _, e := range in.Entries {
			if !e.Author.Team {
				continue
			}
			// Associate this team reply with any candidate that cited this target URL.
			var cited []string
			for _, cand := range filteredInputs {
				for _, ce := range cand.Entries {
					for _, u := range domain.BasecampURLsIn(ce.ContentHTML + " " + ce.Text) {
						if _, _, rec, uerr := domain.ParseBasecampRecordingURL(u); uerr == nil && rec == in.RecordingID {
							cited = append(cited, cand.AppURL)
						}
					}
				}
			}
			if len(cited) > 0 {
				teamActivity = append(teamActivity, domain.BasecampCatchupTeamActivity{
					RecordingID: e.ID,
					ThreadID:    in.RecordingID,
					ThreadTitle: in.Title,
					ThreadURL:   in.AppURL,
					CommentURL:  e.AppURL,
					Author:      e.Author,
					CreatedAt:   e.CreatedAt,
					ContentHTML: e.ContentHTML,
					LinkedURLs:  cited,
				})
			}
		}
	}

	return filteredInputs, teamActivity, apiClean, errs, nil
}

func isCandidateInList(recID int64, list []domain.BasecampThread) bool {
	for _, c := range list {
		if c.RecordingID == recID {
			return true
		}
	}
	return false
}

type catchupRecordingDetail struct {
	ID          int64                       `json:"id"`
	Title       string                      `json:"title"`
	Content     string                      `json:"content"`
	Description string                      `json:"description"`
	AppURL      string                      `json:"app_url"`
	CreatedAt   time.Time                   `json:"created_at"`
	DueOn       string                      `json:"due_on"`
	Completed   bool                        `json:"completed"`
	Status      string                      `json:"status"`
	Parent      *domain.BasecampRecordRef   `json:"parent"`
	Creator     *domain.BasecampPersonWire  `json:"creator"`
	Assignees   []domain.BasecampPersonWire `json:"assignees"`
}

func (s *BasecampService) fetchRecordingDetail(
	ctx context.Context,
	conn *domain.BasecampConnection,
	projectID, recordingID int64,
	typ string,
) (*catchupRecordingDetail, error) {
	var path string
	switch typ {
	case "Todo":
		path = fmt.Sprintf("/buckets/%d/todos/%d.json", projectID, recordingID)
	case "Kanban::Card":
		path = fmt.Sprintf("/buckets/%d/card_tables/cards/%d.json", projectID, recordingID)
	case "Message":
		path = fmt.Sprintf("/buckets/%d/messages/%d.json", projectID, recordingID)
	case "Document":
		path = fmt.Sprintf("/buckets/%d/documents/%d.json", projectID, recordingID)
	case "Upload":
		path = fmt.Sprintf("/buckets/%d/uploads/%d.json", projectID, recordingID)
	default:
		return nil, nil
	}
	var out catchupRecordingDetail
	_, _, err := s.pacedGet(ctx, conn.OrgID, s.accountURL(conn, path), &out)
	if err != nil {
		return nil, err
	}
	return &out, nil
}

func (s *BasecampService) fetchThreadComments(
	ctx context.Context,
	conn *domain.BasecampConnection,
	projectID, recordingID int64,
) ([]basecampCommentWire, error) {
	next := s.accountURL(conn, fmt.Sprintf("/buckets/%d/recordings/%d/comments.json", projectID, recordingID))
	var all []basecampCommentWire
	for page := 0; next != "" && page < catchupCommentPagesLimit; page++ {
		var batch []basecampCommentWire
		h, _, err := s.pacedGet(ctx, conn.OrgID, next, &batch)
		if errors.Is(err, gorm.ErrRecordNotFound) {
			break
		}
		if err != nil {
			return all, err
		}
		all = append(all, batch...)
		next = ""
		if m := reNextLink.FindStringSubmatch(h.Get("Link")); m != nil && strings.HasPrefix(m[1], s.cfg.APIURL+"/") {
			next = m[1]
		}
	}
	sort.SliceStable(all, func(i, j int) bool {
		if !all[i].CreatedAt.Equal(all[j].CreatedAt) {
			return all[i].CreatedAt.Before(all[j].CreatedAt)
		}
		return all[i].ID < all[j].ID
	})
	return all, nil
}

func (s *BasecampService) catchupPersonFromWire(
	orgID string,
	w domain.BasecampPersonWire,
	people map[int64]domain.BasecampPerson,
	teams map[int64]bool,
	memberNames map[string]string,
) domain.BasecampCatchupPerson {
	p := domain.BasecampCatchupPerson{
		PersonID: w.ID,
		SGID:     w.AttachableSGID,
		Name:     strings.TrimSpace(w.Name),
		Client:   w.Client,
	}
	var companyID int64
	if w.Company != nil {
		companyID = w.Company.ID
	}
	if bp, ok := people[w.ID]; ok {
		if p.Name == "" {
			p.Name = bp.Name
		}
		if p.SGID == "" {
			p.SGID = bp.SGID
		}
		p.Client = p.Client || bp.Client
		p.NoReplyExpected = bp.NoReplyExpected
		if companyID == 0 {
			companyID = bp.CompanyID
		}
		if bp.UserID != "" && s.repo.IsMember(orgID, bp.UserID) {
			p.UserID = bp.UserID
			p.Matched = true
			if name := memberNames[bp.UserID]; name != "" {
				p.Name = name
			}
		}
	}
	p.External, p.Team = domain.BasecampPersonSide(p.Client, p.Matched, companyID, teams)
	return p
}

func (s *BasecampService) catchupMentionsFromHTML(
	orgID, htmlBody string,
	people map[int64]domain.BasecampPerson,
	teams map[int64]bool,
	memberNames map[string]string,
) []domain.BasecampCatchupPerson {
	var out []domain.BasecampCatchupPerson
	for _, m := range domain.ExtractBasecampMentions(htmlBody) {
		var bp *domain.BasecampPerson
		if m.PersonID != 0 {
			if found, ok := people[m.PersonID]; ok {
				cp := found
				bp = &cp
			}
		}
		if bp == nil && m.SGID != "" {
			for _, candidate := range people {
				if candidate.SGID == m.SGID {
					cp := candidate
					bp = &cp
					break
				}
			}
		}
		if bp != nil {
			out = append(out, s.catchupPersonFromWire(orgID, domain.BasecampPersonWire{
				ID:             bp.PersonID,
				Name:           bp.Name,
				AttachableSGID: bp.SGID,
				Client:         bp.Client,
				Company:        &domain.BasecampCompany{ID: bp.CompanyID, Name: bp.CompanyName},
			}, people, teams, memberNames))
		} else if m.PersonID != 0 || m.SGID != "" {
			out = append(out, domain.BasecampCatchupPerson{PersonID: m.PersonID, SGID: m.SGID})
		}
	}
	return out
}
