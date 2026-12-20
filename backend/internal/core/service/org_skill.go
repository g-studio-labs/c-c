package service

import (
	"errors"
	"slices"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

var (
	ErrOrgSkillInvalidSpace    = errors.New("space does not belong to this organization")
	ErrOrgSkillInvalidDecision = errors.New("one or more decisionIds do not exist in this organization")
)

// OrgSkillService handles validation, versioning, and live decision resolution for organization skills.
type OrgSkillService struct {
	repo *repository.OrgSkillRepository
}

func NewOrgSkillService(repo *repository.OrgSkillRepository) *OrgSkillService {
	return &OrgSkillService{repo: repo}
}

func (s *OrgSkillService) Create(orgID, userID string, req domain.CreateOrgSkillRequest) (*domain.OrgSkillDetail, error) {
	slug, err := domain.ValidateOrgSkillSlug(req.Slug)
	if err != nil {
		return nil, err
	}
	name, desc, body, decisionIDs, files, changeNote, err := domain.ValidateOrgSkillFields(
		req.Name, req.Description, req.Body, req.DecisionIDs, req.Files, req.ChangeNote,
	)
	if err != nil {
		return nil, err
	}
	spaceID := strings.TrimSpace(req.SpaceID)
	ok, err := s.repo.ValidateSpaceInOrg(orgID, spaceID)
	if err != nil {
		return nil, err
	}
	if !ok {
		return nil, ErrOrgSkillInvalidSpace
	}

	resolved, missing, err := s.repo.ResolveOrgDecisions(orgID, decisionIDs)
	if err != nil {
		return nil, err
	}
	if len(missing) > 0 {
		return nil, ErrOrgSkillInvalidDecision
	}

	enabled := true
	if req.Enabled != nil {
		enabled = *req.Enabled
	}
	if changeNote == "" {
		changeNote = "Initial version"
	}

	renderedMD, renderedSHA := domain.RenderOrgSkill(slug, desc, body, 1, resolved, files)
	now := time.Now().UTC()
	skill := &domain.OrgSkill{
		OrgID:          orgID,
		SpaceID:        spaceID,
		Slug:           slug,
		Name:           name,
		Description:    desc,
		Body:           body,
		DecisionIDs:    decisionIDs,
		Files:          files,
		Enabled:        enabled,
		Version:        1,
		RenderedSHA256: renderedSHA,
		CreatedByID:    userID,
		UpdatedByID:    userID,
	}
	skill.CreatedAt = now
	skill.UpdatedAt = now

	v1 := &domain.OrgSkillVersion{
		OrgID:            orgID,
		Version:          1,
		Name:             name,
		Description:      desc,
		Body:             body,
		DecisionIDs:      decisionIDs,
		Files:            files,
		RenderedMarkdown: renderedMD,
		RenderedSHA256:   renderedSHA,
		ChangeNote:       changeNote,
		CreatedByID:      userID,
		CreatedAt:        now,
	}

	if err := s.repo.Create(skill, v1); err != nil {
		return nil, err
	}
	return s.Get(orgID, skill.ID, 0)
}

func (s *OrgSkillService) List(orgID, spaceID string, includeDisabled bool) ([]domain.OrgSkillSummary, error) {
	skills, err := s.repo.List(orgID, strings.TrimSpace(spaceID), includeDisabled)
	if err != nil {
		return nil, err
	}
	ids := make([]string, len(skills))
	for i := range skills {
		ids[i] = skills[i].ID
	}
	latestBySkill, err := s.repo.LatestVersionsBySkillIDs(ids)
	if err != nil {
		return nil, err
	}
	authorIDs := make([]string, 0, len(latestBySkill))
	seenAuthor := make(map[string]bool)
	for _, v := range latestBySkill {
		if v.CreatedByID != "" && !seenAuthor[v.CreatedByID] {
			seenAuthor[v.CreatedByID] = true
			authorIDs = append(authorIDs, v.CreatedByID)
		}
	}
	names, err := s.repo.UserNames(authorIDs)
	if err != nil {
		return nil, err
	}

	out := make([]domain.OrgSkillSummary, 0, len(skills))
	for _, sk := range skills {
		resolved, _, err := s.repo.ResolveOrgDecisions(orgID, sk.DecisionIDs)
		if err != nil {
			return nil, err
		}
		_, liveSHA := domain.RenderOrgSkill(sk.Slug, sk.Description, sk.Body, sk.Version, resolved, sk.Files)

		var latest *domain.OrgSkillVersionSummary
		if v, ok := latestBySkill[sk.ID]; ok {
			latest = &domain.OrgSkillVersionSummary{
				ID:             v.ID,
				Version:        v.Version,
				RenderedSHA256: liveSHA,
				ChangeNote:     v.ChangeNote,
				CreatedByID:    v.CreatedByID,
				CreatedByName:  names[v.CreatedByID],
				CreatedAt:      v.CreatedAt,
			}
		}
		decisionIDs := sk.DecisionIDs
		if decisionIDs == nil {
			decisionIDs = []string{}
		}
		out = append(out, domain.OrgSkillSummary{
			ID:                sk.ID,
			OrgID:             sk.OrgID,
			SpaceID:           sk.SpaceID,
			Slug:              sk.Slug,
			Name:              sk.Name,
			Description:       sk.Description,
			Enabled:           sk.Enabled,
			Version:           sk.Version,
			RenderedSHA256:    liveSHA,
			DecisionIDs:       decisionIDs,
			ResolvedDecisions: resolved,
			FileCount:         len(sk.Files),
			LatestVersion:     latest,
			UpdatedAt:         sk.UpdatedAt,
			CreatedAt:         sk.CreatedAt,
		})
	}
	return out, nil
}

func (s *OrgSkillService) Get(orgID, slugOrID string, version int) (*domain.OrgSkillDetail, error) {
	sk, err := s.repo.FindBySlugOrID(orgID, strings.TrimSpace(slugOrID))
	if err != nil {
		return nil, err
	}
	vers, err := s.repo.Versions(sk.ID)
	if err != nil {
		return nil, err
	}
	authorIDs := make([]string, 0, len(vers))
	seenAuthor := make(map[string]bool)
	for _, v := range vers {
		if v.CreatedByID != "" && !seenAuthor[v.CreatedByID] {
			seenAuthor[v.CreatedByID] = true
			authorIDs = append(authorIDs, v.CreatedByID)
		}
	}
	names, err := s.repo.UserNames(authorIDs)
	if err != nil {
		return nil, err
	}

	summaries := make([]domain.OrgSkillVersionSummary, len(vers))
	for i, v := range vers {
		summaries[i] = domain.OrgSkillVersionSummary{
			ID:             v.ID,
			Version:        v.Version,
			RenderedSHA256: v.RenderedSHA256,
			ChangeNote:     v.ChangeNote,
			CreatedByID:    v.CreatedByID,
			CreatedByName:  names[v.CreatedByID],
			CreatedAt:      v.CreatedAt,
		}
	}

	effectiveVer := sk.Version
	name := sk.Name
	desc := sk.Description
	body := sk.Body
	decisionIDs := sk.DecisionIDs
	files := sk.Files
	var renderedMD, renderedSHA string
	var resolved []domain.ResolvedOrgSkillDecision

	if version > 0 && version != sk.Version {
		hv, err := s.repo.Version(sk.ID, version)
		if err != nil {
			return nil, err
		}
		effectiveVer = hv.Version
		name = hv.Name
		desc = hv.Description
		body = hv.Body
		decisionIDs = hv.DecisionIDs
		files = hv.Files
		renderedMD = hv.RenderedMarkdown
		renderedSHA = hv.RenderedSHA256
		resolved, _, err = s.repo.ResolveOrgDecisions(orgID, hv.DecisionIDs)
		if err != nil {
			return nil, err
		}
	} else {
		resolved, _, err = s.repo.ResolveOrgDecisions(orgID, sk.DecisionIDs)
		if err != nil {
			return nil, err
		}
		renderedMD, renderedSHA = domain.RenderOrgSkill(sk.Slug, sk.Description, sk.Body, sk.Version, resolved, sk.Files)
	}

	if decisionIDs == nil {
		decisionIDs = []string{}
	}
	if files == nil {
		files = []domain.OrgSkillFile{}
	}

	return &domain.OrgSkillDetail{
		ID:                sk.ID,
		OrgID:             sk.OrgID,
		SpaceID:           sk.SpaceID,
		Slug:              sk.Slug,
		Name:              name,
		Description:       desc,
		Body:              body,
		Enabled:           sk.Enabled,
		Version:           sk.Version,
		EffectiveVersion:  effectiveVer,
		RenderedMarkdown:  renderedMD,
		RenderedSHA256:    renderedSHA,
		DecisionIDs:       decisionIDs,
		ResolvedDecisions: resolved,
		Files:             files,
		Versions:          summaries,
		CreatedByID:       sk.CreatedByID,
		UpdatedByID:       sk.UpdatedByID,
		CreatedAt:         sk.CreatedAt,
		UpdatedAt:         sk.UpdatedAt,
	}, nil
}

func (s *OrgSkillService) Update(orgID, slugOrID, userID string, req domain.UpdateOrgSkillRequest) (*domain.OrgSkillDetail, error) {
	sk, err := s.repo.FindBySlugOrID(orgID, strings.TrimSpace(slugOrID))
	if err != nil {
		return nil, err
	}

	name := sk.Name
	if req.Name != nil {
		name = *req.Name
	}
	desc := sk.Description
	if req.Description != nil {
		desc = *req.Description
	}
	body := sk.Body
	if req.Body != nil {
		body = *req.Body
	}
	spaceID := sk.SpaceID
	if req.SpaceID != nil {
		spaceID = strings.TrimSpace(*req.SpaceID)
	}
	decisionIDs := sk.DecisionIDs
	if req.DecisionIDs != nil {
		decisionIDs = *req.DecisionIDs
	}
	files := sk.Files
	if req.Files != nil {
		files = *req.Files
	}
	enabled := sk.Enabled
	if req.Enabled != nil {
		enabled = *req.Enabled
	}

	normName, normDesc, normBody, normDecisions, normFiles, changeNote, err := domain.ValidateOrgSkillFields(
		name, desc, body, decisionIDs, files, req.ChangeNote,
	)
	if err != nil {
		return nil, err
	}

	if spaceID != sk.SpaceID {
		ok, err := s.repo.ValidateSpaceInOrg(orgID, spaceID)
		if err != nil {
			return nil, err
		}
		if !ok {
			return nil, ErrOrgSkillInvalidSpace
		}
	}

	resolved, missing, err := s.repo.ResolveOrgDecisions(orgID, normDecisions)
	if err != nil {
		return nil, err
	}
	if len(missing) > 0 {
		return nil, ErrOrgSkillInvalidDecision
	}

	contentChanged := normName != sk.Name ||
		normDesc != sk.Description ||
		normBody != sk.Body ||
		spaceID != sk.SpaceID ||
		!slices.Equal(normDecisions, sk.DecisionIDs) ||
		!slices.Equal(normFiles, sk.Files)

	var nextVer *domain.OrgSkillVersion
	if contentChanged {
		nextVerNum := sk.Version + 1
		renderedMD, renderedSHA := domain.RenderOrgSkill(sk.Slug, normDesc, normBody, nextVerNum, resolved, normFiles)
		sk.Version = nextVerNum
		sk.RenderedSHA256 = renderedSHA
		nextVer = &domain.OrgSkillVersion{
			OrgID:            orgID,
			Version:          nextVerNum,
			Name:             normName,
			Description:      normDesc,
			Body:             normBody,
			DecisionIDs:      normDecisions,
			Files:            normFiles,
			RenderedMarkdown: renderedMD,
			RenderedSHA256:   renderedSHA,
			ChangeNote:       changeNote,
			CreatedByID:      userID,
			CreatedAt:        time.Now().UTC(),
		}
	} else {
		_, liveSHA := domain.RenderOrgSkill(sk.Slug, normDesc, normBody, sk.Version, resolved, normFiles)
		sk.RenderedSHA256 = liveSHA
	}

	sk.SpaceID = spaceID
	sk.Name = normName
	sk.Description = normDesc
	sk.Body = normBody
	sk.DecisionIDs = normDecisions
	sk.Files = normFiles
	sk.Enabled = enabled
	sk.UpdatedByID = userID

	if err := s.repo.Update(sk, nextVer); err != nil {
		return nil, err
	}
	return s.Get(orgID, sk.ID, 0)
}

func (s *OrgSkillService) Delete(orgID, slugOrID string) error {
	return s.repo.Delete(orgID, strings.TrimSpace(slugOrID))
}

// ContextSkills returns active organization skills with live rendered SHA-256 digests for get_context.
func (s *OrgSkillService) ContextSkills(orgID, spaceID string) ([]domain.ContextOrgSkill, error) {
	skills, err := s.repo.List(orgID, spaceID, false)
	if err != nil {
		return nil, err
	}
	out := make([]domain.ContextOrgSkill, 0, len(skills))
	for _, sk := range skills {
		resolved, _, err := s.repo.ResolveOrgDecisions(orgID, sk.DecisionIDs)
		if err != nil {
			return nil, err
		}
		_, liveSHA := domain.RenderOrgSkill(sk.Slug, sk.Description, sk.Body, sk.Version, resolved, sk.Files)
		out = append(out, domain.ContextOrgSkill{
			Slug:           sk.Slug,
			Name:           sk.Name,
			Version:        sk.Version,
			RenderedSHA256: liveSHA,
			SpaceID:        sk.SpaceID,
		})
	}
	return out, nil
}
