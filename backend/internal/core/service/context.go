package service

import (
	"errors"
	"slices"
	"strings"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// ContextService junta el mapa de contexto de un espacio (domain.ContextMap).
// Sólo lee; quién puede pedirlo lo decide el handler.
type ContextService struct {
	tasks  *repository.TaskRepository
	docs   *repository.DocRepository
	github *repository.GitHubRepository
	repo   *repository.ContextRepository
	inc    *repository.IncidentRepository
	skills *OrgSkillService
}

func NewContextService(db *gorm.DB) *ContextService {
	return &ContextService{
		tasks:  repository.NewTaskRepository(db),
		docs:   repository.NewDocRepository(db),
		github: repository.NewGitHubRepository(db),
		repo:   repository.NewContextRepository(db),
		inc:    repository.NewIncidentRepository(db),
		skills: NewOrgSkillService(repository.NewOrgSkillRepository(db)),
	}
}

// MyRequests: los pedidos abiertos a esta persona y los cinco primeros.
func (s *ContextService) MyRequests(orgIDs []string, userID string) domain.MyOpenRequests {
	return NewRequestService(s.tasks.RequestRepo(), s.tasks, s.docs, nil, nil).MyOpen(orgIDs, userID, 5)
}

// ErrContextRepoNotLinked: el repo no está atado a ningún espacio de las
// organizaciones de quien pregunta (o no existe para él, que es lo mismo).
var ErrContextRepoNotLinked = errors.New("context-repo-not-linked")

// ResolveRepo: el espacio al que está atado `owner/name`, entre las
// organizaciones dadas. Un repo conectado pero sin espacio no cuenta.
func (s *ContextService) ResolveRepo(fullName string, orgIDs []string) (spaceID, orgID string, err error) {
	fullName = strings.TrimSpace(fullName)
	for _, o := range orgIDs {
		r, err := s.github.FindRepoByName(o, fullName)
		if err == nil && r.SpaceID != "" {
			return r.SpaceID, r.OrgID, nil
		}
	}
	return "", "", ErrContextRepoNotLinked
}

// Map junta el mapa entero de un espacio de `orgID`. `repo` va en la respuesta
// si el espacio se resolvió por él.
func (s *ContextService) Map(orgID, spaceID string, repo *domain.ContextRepo) (domain.ContextMap, error) {
	return s.MapWith(orgID, spaceID, repo, domain.ContextOptions{})
}

// MapWith: el mapa recortado como pidan las opciones (ver ContextOptions).
func (s *ContextService) MapWith(orgID, spaceID string, repo *domain.ContextRepo, opts domain.ContextOptions) (domain.ContextMap, error) {
	out := domain.ContextMap{Repo: repo, Nodes: []domain.ContextNode{}, RepoDocs: []domain.ContextRepoDoc{}, InProgress: []domain.ContextTask{}}
	trees, err := s.tasks.Tree([]string{orgID}, false, orgID)
	if err != nil {
		return out, err
	}
	var tree *domain.SpaceTree
	for i := range trees {
		if trees[i].ID == spaceID {
			tree = &trees[i]
		}
	}
	if tree == nil {
		return out, gorm.ErrRecordNotFound
	}
	out.Space = domain.ContextSpace{ID: tree.ID, Name: tree.Name, Key: tree.Key, OrgID: orgID, OrgName: s.repo.OrgName(orgID)}

	// El árbol, en el orden del navegador: el espacio, sus listas sueltas, y
	// cada carpeta con lo suyo.
	out.Nodes = append(out.Nodes, domain.ContextNode{Kind: domain.DocOwnerSpace, ID: tree.ID, Name: tree.Name, Path: tree.Name, ProjectID: tree.ProjectID})
	addLists := func(path string, lists []domain.ListSummary) {
		for _, l := range lists {
			out.Nodes = append(out.Nodes, domain.ContextNode{
				Kind: domain.DocOwnerList, ID: l.ID, Name: l.Name, Path: path + " › " + l.Name,
				ProjectID: l.ProjectID, OpenCount: int(l.OpenCount),
			})
		}
	}
	addLists(tree.Name, tree.Lists)
	var addFolders func(path string, folders []domain.FolderTree)
	addFolders = func(path string, folders []domain.FolderTree) {
		for _, f := range folders {
			p := path + " › " + f.Name
			out.Nodes = append(out.Nodes, domain.ContextNode{Kind: domain.DocOwnerFolder, ID: f.ID, Name: f.Name, Path: p})
			addLists(p, f.Lists)
			addFolders(p, f.Folders)
		}
	}
	addFolders(tree.Name, tree.Folders)

	// Los documentos de los nodos (los ids hacen falta también para los
	// cambios, así que se buscan una vez).
	ids := make([]string, len(out.Nodes))
	for i, n := range out.Nodes {
		ids[i] = n.ID
	}
	docs, err := s.repo.Docs(orgID, ids)
	if err != nil {
		return out, err
	}
	if opts.Wants("docs") {
		if err := s.attachDocs(orgID, &out, docs, opts.Node); err != nil {
			return out, err
		}
	}

	if opts.Wants("repoDocs") {
		repoDocs, err := s.repo.RepoDocs(orgID, spaceID, domain.ContextMaxRepoDocs)
		if err != nil {
			return out, err
		}
		if len(repoDocs) > domain.ContextMaxRepoDocs {
			repoDocs = repoDocs[:domain.ContextMaxRepoDocs]
			out.Truncated = append(out.Truncated, "repoDocs")
		}
		out.RepoDocs = append(out.RepoDocs, repoDocs...)
	}

	if opts.Wants("inProgress") {
		tasks, err := s.repo.InProgress(spaceID, domain.ContextMaxInProgress)
		if err != nil {
			return out, err
		}
		if len(tasks) > domain.ContextMaxInProgress {
			tasks = tasks[:domain.ContextMaxInProgress]
			out.Truncated = append(out.Truncated, "inProgress")
		}
		if err := s.decorateTasks(tree.Key, tasks); err != nil {
			return out, err
		}
		// An extra: without it the map still says what is in progress.
		ids := make([]string, len(tasks))
		for i := range tasks {
			ids[i] = tasks[i].ID
		}
		if counts, err := s.tasks.RequirementCounts(orgID, ids); err == nil {
			for i := range tasks {
				c := counts[tasks[i].ID]
				tasks[i].Requirements = &c
			}
		}
		out.InProgress = append(out.InProgress, tasks...)
	}

	// `ready` sólo si se pide por nombre: es lo abierto entero, y el mapa por
	// defecto no lo lleva para no crecer con cada tarea pendiente.
	if slices.Contains(opts.Only, "ready") {
		ready, err := s.repo.Ready(spaceID, domain.ContextMaxInProgress)
		if err != nil {
			return out, err
		}
		if len(ready) > domain.ContextMaxInProgress {
			ready = ready[:domain.ContextMaxInProgress]
			out.Truncated = append(out.Truncated, "ready")
		}
		if err := s.decorateTasks(tree.Key, ready); err != nil {
			return out, err
		}
		out.Ready = ready
	}

	if opts.Since != nil && opts.Wants("changes") {
		changes, err := s.changes(orgID, spaceID, tree.Key, *opts.Since, out.Nodes, docs)
		if err != nil {
			return out, err
		}
		if len(changes.Tasks) > domain.ContextMaxInProgress {
			changes.Tasks = changes.Tasks[:domain.ContextMaxInProgress]
			out.Truncated = append(out.Truncated, "changes.tasks")
		}
		if len(changes.Incidents) > domain.ContextMaxInProgress {
			changes.Incidents = changes.Incidents[:domain.ContextMaxInProgress]
			out.Truncated = append(out.Truncated, "changes.incidents")
		}
		out.Changes = &changes
	}

	if opts.Wants("orgSkills") && s.skills != nil {
		if orgSkills, err := s.skills.ContextSkills(orgID, spaceID); err == nil && len(orgSkills) > 0 {
			out.OrgSkills = orgSkills
		}
	}
	return out, nil
}

// decorateTasks pone a cada tarea lo que no sale de su fila: la referencia
// (el folio si es de un cliente; si no, la clave del espacio y el número),
// quién la lleva y quién escribió su «dónde quedó».
func (s *ContextService) decorateTasks(spaceKey string, tasks []domain.ContextTask) error {
	ids := make([]string, len(tasks))
	for i := range tasks {
		ids[i] = tasks[i].ID
	}
	assignees, err := s.repo.AssigneesOf(ids)
	if err != nil {
		return err
	}
	blockers, err := s.repo.OpenBlockersOf(ids)
	if err != nil {
		return err
	}
	// Las que ya salieron enteras en una release: la sesión las cierra (un
	// extra: si falla, el mapa sale sin ello).
	shipped, _ := s.github.ShippedOfTasks(ids)
	waiting := OpenRequestsOfTasks(s.tasks.RequestRepo(), ids)
	keys := map[string]string{} // espacio → clave, para las dependencias de otro espacio
	ref := func(spaceID, projectID string, seq int) string {
		if projectID != "" {
			if slug := s.tasks.ProjectSlug(projectID); slug != "" {
				return domain.Folio(slug, seq)
			}
			return ""
		}
		k, ok := keys[spaceID]
		if !ok {
			if sp, err := s.tasks.FindSpace(spaceID); err == nil && sp != nil {
				k = sp.Key
			}
			keys[spaceID] = k
		}
		return domain.SpaceTaskRef(k, seq)
	}
	for i := range tasks {
		t := &tasks[i]
		if t.ProjectID == "" {
			t.Ref = domain.SpaceTaskRef(spaceKey, t.Seq)
		} else if slug := s.tasks.ProjectSlug(t.ProjectID); slug != "" {
			t.Ref = domain.Folio(slug, t.Seq)
		}
		t.Assignees = assignees[t.ID]
		t.OpenRequests = waiting[t.ID]
		t.Shipped = shipped[t.ID]
		if t.HandoffByID != "" {
			t.HandoffBy = s.repo.DisplayName(t.HandoffByID)
			t.HandoffAgent = domain.SignedByAgent(t.HandoffVia, t.HandoffBy, t.HandoffStamp)
		}
		for _, b := range blockers[t.ID] {
			if r := ref(b.SpaceID, b.ProjectID, b.Seq); r != "" {
				t.BlockedBy = append(t.BlockedBy, r)
			}
		}
	}
	return nil
}

// changes: lo que cambió desde `since`. Cada cosa con su nodo y su ruta, para
// saber qué mirar sin abrir nada.
func (s *ContextService) changes(orgID, spaceID, spaceKey string, since time.Time, nodes []domain.ContextNode, docs []repository.ContextDocRow) (domain.ContextChanges, error) {
	out := domain.ContextChanges{Since: since, Tasks: []domain.ContextTask{}, Decisions: []domain.ContextChangedDecision{},
		Docs: []domain.ContextChangedDoc{}, RepoDocs: []domain.ContextRepoDoc{}, Incidents: []domain.ContextIncident{}}
	tasks, err := s.repo.ChangedTasks(spaceID, since, domain.ContextMaxInProgress)
	if err != nil {
		return out, err
	}
	if err := s.decorateTasks(spaceKey, tasks); err != nil {
		return out, err
	}
	out.Tasks = append(out.Tasks, tasks...)

	path := map[string]domain.ContextNode{}
	for _, n := range nodes {
		path[n.ID] = n
	}
	docIDs := make([]string, len(docs))
	owner := map[string]domain.ContextNode{} // doc → nodo
	for i, d := range docs {
		docIDs[i] = d.ID
		owner[d.ID] = path[d.OwnerID]
	}
	decisions, err := s.repo.ChangedDecisions(docIDs, since)
	if err != nil {
		return out, err
	}
	for _, x := range decisions {
		n := owner[x.DocID]
		out.Decisions = append(out.Decisions, domain.ContextChangedDecision{
			ID: x.ID, Title: x.Title, Tag: x.Tag, DecidedAt: x.DecidedAt, OwnerKind: n.Kind, OwnerID: n.ID, Path: n.Path,
		})
	}
	edited, err := s.repo.ChangedDocs(docIDs, since)
	if err != nil {
		return out, err
	}
	for _, x := range edited {
		n := owner[x.DocID]
		out.Docs = append(out.Docs, domain.ContextChangedDoc{
			OwnerKind: n.Kind, OwnerID: n.ID, Path: n.Path, Tab: x.Key, PageID: x.PageID, PageTitle: x.PageTitle, UpdatedAt: x.UpdatedAt,
		})
	}
	// Un extra, como en el índice: si falla, los cambios salen sin ellos.
	// Uno de más, para saber si hay que decir que se recortó (lo hace Map).
	incidents, _ := s.inc.List(domain.IncidentFilter{
		OrgIDs: []string{orgID}, SpaceID: spaceID, Since: &since, Limit: domain.ContextMaxInProgress + 1,
	})
	for _, inc := range incidents {
		out.Incidents = append(out.Incidents, domain.ContextIncidentOf(inc))
	}
	repoDocs, err := s.repo.ChangedRepoDocs(orgID, spaceID, since)
	if err != nil {
		return out, err
	}
	out.RepoDocs = append(out.RepoDocs, repoDocs...)
	return out, nil
}

// attachDocs pone a cada nodo el índice de su documento, si lo tiene escrito.
// Con `node`, sólo a ése.
func (s *ContextService) attachDocs(orgID string, out *domain.ContextMap, docs []repository.ContextDocRow, node string) error {
	if node != "" {
		var only []repository.ContextDocRow
		for _, d := range docs {
			if d.OwnerID == node {
				only = append(only, d)
			}
		}
		docs = only
	}
	if len(docs) == 0 {
		return nil
	}
	marks, err := s.docs.HasDoc(orgID)
	if err != nil {
		return err
	}
	docIDs := make([]string, len(docs))
	byOwner := map[string]string{} // "kind:id" → doc
	for i, d := range docs {
		docIDs[i] = d.ID
		byOwner[string(d.OwnerKind)+":"+d.OwnerID] = d.ID
	}
	tabs, err := s.repo.Tabs(docIDs)
	if err != nil {
		return err
	}
	pages, err := s.repo.Pages(docIDs, orgID, out.Space.ID)
	if err != nil {
		return err
	}
	decisions, err := s.repo.Decisions(docIDs)
	if err != nil {
		return err
	}

	built := map[string]*domain.ContextDoc{}
	get := func(docID string) *domain.ContextDoc {
		if built[docID] == nil {
			built[docID] = &domain.ContextDoc{Tabs: []domain.ContextTab{}}
		}
		return built[docID]
	}
	// Las pestañas en su orden de siempre, no en el que salgan de la base.
	order := map[domain.DocTabKey]int{}
	for i, k := range domain.DocTabKeys {
		order[k] = i
	}
	// Las secciones con su id y sus decisiones son un extra: si fallan, el
	// mapa sale con los títulos solos, como antes.
	sections, _ := s.repo.TabSections(docIDs)
	for _, t := range tabs {
		d := get(t.DocID)
		d.Tabs = append(d.Tabs, domain.ContextTab{
			Key: t.Key, Chars: len([]rune(t.Body)),
			Headings: contextHeadings(t.Body, sections[t.DocID+"|"+string(t.Key)]),
		})
	}
	for _, d := range built {
		slices.SortStableFunc(d.Tabs, func(a, b domain.ContextTab) int { return order[a.Key] - order[b.Key] })
	}
	// Lo que mordió en cada nodo. Un extra, como las secciones: si falla, el
	// mapa sale sin ello.
	incidents, _ := s.inc.ForDocs(orgID, docIDs)
	truncatedIncidents := false
	for docID, list := range incidents {
		d := get(docID)
		for _, inc := range list {
			switch {
			case inc.Status != domain.IncidentOpen:
				d.FixedIncidents++
			case len(d.Incidents) == domain.ContextMaxIncidents:
				truncatedIncidents = true
			default:
				d.Incidents = append(d.Incidents, domain.ContextIncidentOf(inc))
			}
		}
	}
	if truncatedIncidents {
		out.Truncated = append(out.Truncated, "incidents")
	}
	truncatedPages, truncatedDecisions := false, false
	for _, p := range pages {
		d := get(p.DocID)
		if len(d.Pages) == domain.ContextMaxPagesPerDoc {
			truncatedPages = true
			continue
		}
		d.Pages = append(d.Pages, domain.ContextPage{ID: p.ID, Title: p.Title, ParentID: p.ParentID, MirrorOf: p.MirrorOf})
	}
	for _, x := range decisions {
		d := get(x.DocID)
		if len(d.Decisions) == domain.ContextMaxDecisions {
			truncatedDecisions = true
			continue
		}
		d.Decisions = append(d.Decisions, domain.ContextDecision{ID: x.ID, Title: x.Title, Tag: x.Tag, DecidedAt: x.DecidedAt})
	}
	if truncatedPages {
		out.Truncated = append(out.Truncated, "pages")
	}
	if truncatedDecisions {
		out.Truncated = append(out.Truncated, "decisions")
	}

	for i := range out.Nodes {
		n := &out.Nodes[i]
		key := string(n.Kind) + ":" + n.ID
		d := built[byOwner[key]]
		if d == nil {
			continue
		}
		if m, ok := marks[key]; ok {
			d.Maintainer, d.ReviewedAt, d.Stale = m.MaintainerName, m.ReviewedAt, m.Stale
			d.ChangesRequested = m.ChangesRequested
		}
		n.Doc = d
	}
	return nil
}

func (s *ContextService) FindSpace(id string) (*domain.TaskSpace, error) {
	return s.tasks.FindSpace(id)
}

// contextHeadings: los títulos de una pestaña hasta el nivel del mapa, cada
// uno con el id de su sección y sus decisiones. Se emparejan por su puesto en
// la pestaña, y sólo si el título casa: una sección atrasada (ver
// `DocRepository.syncSections`) sale sin id antes que con el de otra.
func contextHeadings(body string, secs map[int]repository.ContextSection) []domain.MarkdownHeading {
	out := []domain.MarkdownHeading{}
	for _, p := range domain.SplitSections(body) {
		if p.Level > domain.ContextMaxHeadingLevel {
			continue
		}
		h := domain.MarkdownHeading{Text: p.Heading, Level: p.Level}
		if s, ok := secs[p.Index]; ok && s.Heading == p.Heading {
			h.ID, h.Decisions = s.ID, s.Decisions
		}
		out = append(out, h)
	}
	return out
}
