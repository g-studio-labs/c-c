package service

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
)

// La carga de hilos desde una fecha y el barrido de Docs & Files
// (command-and-control-581). Ver domain/basecamp_backfill.go.

const (
	// basecampPace: el hueco entre dos llamadas de la carga o el barrido.
	// Basecamp deja 50 cada 10 s por token; a 4 por segundo queda sitio para
	// los webhooks, que leen con el mismo token.
	basecampPace = 250 * time.Millisecond
	// basecampRetries: las veces que se espera a un 429 antes de dejar el
	// tipo. basecampMaxRetryAfter: lo más que se espera a uno.
	basecampRetries       = 4
	basecampMaxRetryAfter = time.Minute
	// basecampBackfillPages: las páginas que se leen por proyecto y tipo.
	// Ciento veinte días de una agencia caben de sobra.
	basecampBackfillPages = 400
	// basecampSweepEvery y basecampSweepWindow: cada cuánto se barre Docs &
	// Files y cuánto hacia atrás. La ventana es más que el hueco: un barrido
	// que no pudo leer lo recoge el siguiente.
	basecampSweepEvery  = 15 * time.Minute
	basecampSweepWindow = 3 * time.Hour
	// basecampBackfillTimeout: lo más que dura una carga.
	basecampBackfillTimeout = 30 * time.Minute
)

// basecampPacer: el ritmo de las llamadas de la carga. Wait antes de cada
// una, y Sleep lo que pida un 429.
type basecampPacer interface {
	Wait(ctx context.Context) error
	Sleep(ctx context.Context, d time.Duration) error
}

type tickPacer struct {
	mu    sync.Mutex
	every time.Duration
	next  time.Time
}

func (p *tickPacer) Wait(ctx context.Context) error {
	p.mu.Lock()
	now := time.Now()
	at := p.next
	if at.Before(now) {
		at = now
	}
	p.next = at.Add(p.every)
	p.mu.Unlock()
	return p.Sleep(ctx, time.Until(at))
}

func (p *tickPacer) Sleep(ctx context.Context, d time.Duration) error {
	if d <= 0 {
		return ctx.Err()
	}
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-ctx.Done():
		return ctx.Err()
	case <-t.C:
		return nil
	}
}

// WithPacer: otro ritmo, para las pruebas.
func (s *BasecampService) WithPacer(p basecampPacer) *BasecampService {
	s.pacer = p
	return s
}

// WithSpawn: cómo se lanza una carga; por defecto, en otra gorutina. Las
// pruebas la corren en el sitio.
func (s *BasecampService) WithSpawn(spawn func(func())) *BasecampService {
	s.spawn = spawn
	return s
}

func (s *BasecampService) pace() basecampPacer {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.pacer == nil {
		s.pacer = &tickPacer{every: basecampPace}
	}
	return s.pacer
}

// ParseBackfillSince: la fecha desde la que cargar, un día (`2026-11-01`,
// desde su medianoche UTC) o un instante RFC 3339. Ni futura ni más vieja
// que BasecampBackfillMaxAge.
func ParseBackfillSince(raw string, now time.Time) (time.Time, error) {
	raw = strings.TrimSpace(raw)
	t, err := time.Parse("2006-01-02", raw)
	if err != nil {
		if t, err = time.Parse(time.RFC3339, raw); err != nil {
			return time.Time{}, domain.ErrBasecampBackfillSince
		}
	}
	t = t.UTC()
	if t.After(now) || t.Before(now.Add(-domain.BasecampBackfillMaxAge)) {
		return time.Time{}, domain.ErrBasecampBackfillSince
	}
	return t, nil
}

// StartBackfill lanza una carga de la org desde `since`. Sin `apply`, ensayo.
// Contesta en seguida con la carga en marcha; cómo acabó se lee con
// BackfillRun.
func (s *BasecampService) StartBackfill(orgID, userID, since string, apply bool) (*domain.BasecampBackfillRun, error) {
	from, err := ParseBackfillSince(since, s.now())
	if err != nil {
		return nil, err
	}
	if !s.Configured() {
		return nil, domain.ErrBasecampOff
	}
	run := &domain.BasecampBackfillRun{OrgID: orgID, StartedByID: userID, Since: from, Apply: apply}
	if err := s.repo.StartBackfill(run, s.now()); err != nil {
		return nil, err
	}
	spawn := s.spawn
	if spawn == nil {
		spawn = func(f func()) { go f() }
	}
	spawn(func() {
		ctx, cancel := context.WithTimeout(context.Background(), basecampBackfillTimeout)
		defer cancel()
		rep, err := s.Backfill(ctx, orgID, from, backfillOptions{apply: apply, syncPeople: apply, types: domain.BasecampBackfillTypes})
		if err != nil {
			lg.Warn(fmt.Sprintf("basecamp: backfill of org %s: %v", orgID, err))
		}
		if ferr := s.repo.FinishBackfill(run.ID, rep, err, s.now()); ferr != nil {
			lg.Error("basecamp: saving how a backfill ended: " + ferr.Error())
		}
	})
	return run, nil
}

func (s *BasecampService) BackfillRun(orgID, id string) (*domain.BasecampBackfillRun, error) {
	return s.repo.BackfillRun(orgID, id)
}

func (s *BasecampService) BackfillRuns(orgID string) ([]domain.BasecampBackfillRun, error) {
	return s.repo.BackfillRuns(orgID, 10)
}

// bcSaid: algo que alguien escribió en un hilo, leído de la API.
type bcSaid struct {
	project  *domain.BasecampProject
	item     domain.BasecampRecordingItem
	threadID int64
	title    string
	appURL   string
	typ      string
}

// backfillOptions: qué lee una carga y si escribe. syncPeople trae antes la
// gente de cada proyecto, con su empresa: la carga sí, el barrido no (cada
// cuarto de hora sería una llamada por proyecto para nada).
type backfillOptions struct {
	apply      bool
	syncPeople bool
	types      []string
}

// Backfill lee de los proyectos enlazados de la org lo de `types` escrito
// desde `since` y se lo aplica a sus hilos, del más viejo al más nuevo, como
// si hubiera llegado por webhook. Sin `apply` no escribe nada, ni personas:
// aplica lo mismo sobre una copia y cuenta.
func (s *BasecampService) Backfill(ctx context.Context, orgID string, since time.Time, o backfillOptions) (*domain.BasecampBackfillReport, error) {
	apply, types := o.apply, o.types
	rep := &domain.BasecampBackfillReport{Since: since, Apply: apply, Read: map[string]int{},
		Errors: []domain.BasecampBackfillError{}}
	conn, _, err := s.accessToken(orgID)
	if err != nil {
		return rep, err
	}
	projects, err := s.repo.Projects(orgID)
	if err != nil {
		return rep, err
	}
	rep.Projects = len(projects)
	rep.AwaitingBefore = int(s.repo.CountAwaiting(orgID))

	var said []bcSaid
	for i := range projects {
		p := &projects[i]
		if o.syncPeople {
			// La gente del proyecto con su empresa, antes de decidir quién es
			// del equipo. Si Basecamp no contesta, cada uno llega con lo suyo.
			s.syncPeople(orgID, p.ProjectID)
			rep.Requests++
		}
		for _, typ := range types {
			items, n, err := s.listRecordings(ctx, conn, p.ProjectID, typ, since)
			rep.Requests += n
			if err != nil {
				if ctx.Err() != nil {
					return rep, ctx.Err()
				}
				rep.Errors = append(rep.Errors, domain.BasecampBackfillError{ProjectID: p.ProjectID, Type: typ, Error: err.Error()})
			}
			for _, it := range items {
				id, title, appURL, ttype, ok := it.Thread()
				if !ok || it.Creator == nil || it.Creator.ID == 0 || it.Bucket.ID != p.ProjectID {
					continue
				}
				rep.Read[typ]++
				said = append(said, bcSaid{project: p, item: it, threadID: id, title: title, appURL: appURL, typ: ttype})
			}
		}
	}
	// Del más viejo al más nuevo: así queda en cada hilo lo que dejaría el
	// webhook, también quién fue el último cliente.
	sort.SliceStable(said, func(i, k int) bool { return said[i].item.CreatedAt.Before(said[k].item.CreatedAt) })

	ids := make([]int64, 0, len(said))
	seen := map[int64]bool{}
	for _, x := range said {
		if !seen[x.threadID] {
			seen[x.threadID] = true
			ids = append(ids, x.threadID)
		}
	}
	before, err := s.repo.Threads(orgID, ids)
	if err != nil {
		return rep, err
	}
	rep.Threads = len(ids)
	after := make(map[int64]domain.BasecampThread, len(ids))
	for id, t := range before {
		after[id] = t
	}
	write := func(w domain.BasecampThreadWrite) error {
		if apply {
			t, err := s.repo.ApplyToThread(w)
			if err != nil {
				return err
			}
			after[w.RecordingID] = *t
			return nil
		}
		t := after[w.RecordingID]
		if t.RecordingID == 0 {
			t = domain.BasecampThread{OrgID: orgID, RecordingID: w.RecordingID, ProjectID: w.ProjectID}
		}
		t.Apply(w)
		after[w.RecordingID] = t
		return nil
	}
	// La empresa de quien dijo lo último de fuera en cada hilo, para el lado
	// en la lista del informe.
	company := map[int64]int64{}
	projectOf := map[int64]*domain.BasecampProject{}
	for _, x := range said {
		w, companyID, err := s.saidWrite(orgID, x, apply)
		if err != nil {
			return rep, err
		}
		if err := write(w); err != nil {
			return rep, err
		}
		projectOf[x.threadID] = x.project
		if w.External && !w.NoReply {
			// Van del más viejo al más nuevo: se queda la del último.
			company[x.threadID] = companyID
		}
	}
	// Un to-do completado, archivado o en la papelera no espera respuesta. La
	// lista no dice si un to-do está hecho, así que se le pregunta a cada uno
	// de los que quedarían esperando.
	for _, id := range ids {
		t := after[id]
		if !t.AwaitingReply || t.Type != "Todo" {
			continue
		}
		closed, calls, err := s.todoClosed(ctx, conn, t.ProjectID, id)
		rep.Requests += calls
		if err != nil {
			if ctx.Err() != nil {
				return rep, ctx.Err()
			}
			rep.Errors = append(rep.Errors, domain.BasecampBackfillError{ProjectID: t.ProjectID, Type: "Todo", Error: err.Error()})
			continue
		}
		if closed {
			rep.Closed++
		}
		if closed != t.Closed {
			if err := write(domain.BasecampThreadWrite{OrgID: orgID, RecordingID: id, ProjectID: t.ProjectID,
				At: s.now().UTC(), Closed: &closed}); err != nil {
				return rep, err
			}
		}
	}
	teams, err := s.repo.TeamCompanies(orgID)
	if err != nil {
		return rep, err
	}
	rep.Awaiting = []domain.BasecampBackfillThread{}
	delta := 0
	for _, id := range ids {
		old, existed := before[id]
		if !existed {
			rep.NewThreads++
		}
		t := after[id]
		was, is := existed && old.Waiting(), t.Waiting()
		if is {
			ext, team := domain.BasecampPersonSide(t.LastExternalClient, t.LastExternalMatched, company[id], teams)
			name := ""
			if p := projectOf[id]; p != nil {
				name = p.Name
			}
			rep.Awaiting = append(rep.Awaiting, domain.BasecampBackfillThread{ProjectID: t.ProjectID, ProjectName: name,
				RecordingID: id, Type: t.Type, Title: t.Title, AppURL: domain.SafeBasecampURL(t.AppURL),
				AwaitingSince: t.AwaitingSince, LastName: t.LastExternalName, LastAt: t.LastExternalAt,
				External: ext, Team: team, Matched: t.LastExternalMatched})
		}
		if is && !was {
			rep.NowAwaiting++
		}
		switch {
		case is && !was:
			delta++
		case was && !is:
			delta--
		}
	}
	if apply {
		rep.AwaitingAfter = int(s.repo.CountAwaiting(orgID))
	} else {
		rep.AwaitingAfter = rep.AwaitingBefore + delta
	}
	sort.SliceStable(rep.Awaiting, func(i, k int) bool {
		a, b := rep.Awaiting[i].AwaitingSince, rep.Awaiting[k].AwaitingSince
		return a != nil && (b == nil || a.Before(*b))
	})
	return rep, nil
}

// todoClosed: si el to-do está completado, archivado o en la papelera. Uno
// que ya no existe (404) tampoco espera a nadie.
func (s *BasecampService) todoClosed(ctx context.Context, conn *domain.BasecampConnection, projectID, todoID int64) (bool, int, error) {
	var rec domain.BasecampAssignable
	_, calls, err := s.pacedGet(ctx, conn.OrgID, s.accountURL(conn, fmt.Sprintf("/buckets/%d/todos/%d.json", projectID, todoID)), &rec)
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return true, calls, nil
	}
	if err != nil {
		return false, calls, err
	}
	return rec.Completed || (rec.Status != "" && rec.Status != "active"), calls, nil
}

// saidWrite: lo que algo leído de la API le cuenta a su hilo, con el mismo
// criterio que un webhook (trackThread) para decir quién es del equipo.
func (s *BasecampService) saidWrite(orgID string, x bcSaid, apply bool) (domain.BasecampThreadWrite, int64, error) {
	creator := *x.item.Creator
	var person *domain.BasecampPerson
	var err error
	if apply {
		person, err = s.repo.UpsertPerson(orgID, creator)
	} else {
		person, err = s.repo.PreviewPerson(orgID, creator)
	}
	if err != nil {
		return domain.BasecampThreadWrite{}, 0, err
	}
	var companyID int64
	if person != nil {
		companyID = person.CompanyID
	}
	author := s.authorOf(orgID, creator, person)
	return domain.BasecampThreadWrite{OrgID: orgID, RecordingID: x.threadID, ProjectID: x.project.ProjectID,
		Title: clipRunes(strings.TrimSpace(x.title), 300), AppURL: domain.SafeBasecampURL(x.appURL), Type: x.typ,
		Said: true, At: x.item.CreatedAt.UTC(), External: !author.team, AuthorName: strings.TrimSpace(creator.Name),
		AuthorClient: creator.Client || (person != nil && person.Client),
		AuthorUserID: author.userID(), AuthorPersonID: creator.ID, AuthorMatched: author.matched,
		NoReply: person != nil && person.NoReplyExpected,
		Excerpt: domain.BasecampPlainText(x.item.Text(), basecampExcerpt)}, companyID, nil
}

// listRecordings: lo de un tipo escrito en el proyecto desde `since`, del
// más nuevo al más viejo, página a página hasta pasar de la fecha. Devuelve
// también cuántas llamadas hizo.
func (s *BasecampService) listRecordings(ctx context.Context, conn *domain.BasecampConnection, projectID int64, typ string,
	since time.Time) ([]domain.BasecampRecordingItem, int, error) {
	q := url.Values{"type": {typ}, "bucket": {strconv.FormatInt(projectID, 10)}, "status": {"active"},
		"sort": {"created_at"}, "direction": {"desc"}}
	next := s.accountURL(conn, "/projects/recordings.json?"+q.Encode())
	var out []domain.BasecampRecordingItem
	calls := 0
	for page := 0; next != "" && page < basecampBackfillPages; page++ {
		var batch []domain.BasecampRecordingItem
		h, n, err := s.pacedGet(ctx, conn.OrgID, next, &batch)
		calls += n
		if errors.Is(err, gorm.ErrRecordNotFound) {
			break
		}
		if err != nil {
			return out, calls, err
		}
		older := false
		for _, it := range batch {
			if it.CreatedAt.Before(since) {
				older = true
				continue
			}
			out = append(out, it)
		}
		next = ""
		if m := reNextLink.FindStringSubmatch(h.Get("Link")); m != nil && !older && strings.HasPrefix(m[1], s.cfg.APIURL+"/") {
			next = m[1]
		}
	}
	return out, calls, nil
}

// pacedGet: una lectura al ritmo de la carga, que espera lo que pida un 429.
// El token se pide en cada intento: una carga larga puede cruzar una
// renovación.
func (s *BasecampService) pacedGet(ctx context.Context, orgID, u string, out any) (http.Header, int, error) {
	p := s.pace()
	calls := 0
	for attempt := 0; ; attempt++ {
		if err := p.Wait(ctx); err != nil {
			return nil, calls, err
		}
		_, token, err := s.accessToken(orgID)
		if err != nil {
			return nil, calls, err
		}
		calls++
		h, err := s.doCtx(ctx, http.MethodGet, u, token, nil, out)
		var se basecampStatusError
		if !errors.As(err, &se) || se.code != http.StatusTooManyRequests || attempt >= basecampRetries {
			return h, calls, err
		}
		if err := p.Sleep(ctx, retryAfter(h)); err != nil {
			return nil, calls, err
		}
	}
}

// retryAfter: lo que pide esperar un 429, en segundos; sin decirlo, diez.
func retryAfter(h http.Header) time.Duration {
	d := 10 * time.Second
	if h != nil {
		if n, err := strconv.Atoi(strings.TrimSpace(h.Get("Retry-After"))); err == nil && n >= 0 {
			d = time.Duration(n) * time.Second
		}
	}
	return min(d, basecampMaxRetryAfter)
}

// SweepFiles: el barrido de Docs & Files de cada org conectada. Los
// documentos y ficheros nuevos entran como hilos (de fuera, esperando acuse);
// lo que ya entró, o lo que ya contestó el equipo, no cambia.
func (s *BasecampService) SweepFiles(ctx context.Context) {
	if !s.Configured() {
		return
	}
	projects, err := s.repo.AllProjects()
	if err != nil {
		lg.Error("basecamp: listing projects to sweep: " + err.Error())
		return
	}
	orgs := []string{}
	seen := map[string]bool{}
	for _, p := range projects {
		if !seen[p.OrgID] {
			seen[p.OrgID] = true
			orgs = append(orgs, p.OrgID)
		}
	}
	since := s.now().Add(-basecampSweepWindow)
	for _, org := range orgs {
		rep, err := s.Backfill(ctx, org, since, backfillOptions{apply: true, types: domain.BasecampSweepTypes})
		if err != nil {
			lg.Warn(fmt.Sprintf("basecamp: sweeping docs & files of org %s: %v", org, err))
			continue
		}
		for _, e := range rep.Errors {
			lg.Warn(fmt.Sprintf("basecamp: sweeping %s of project %d: %s", e.Type, e.ProjectID, e.Error))
		}
	}
}
