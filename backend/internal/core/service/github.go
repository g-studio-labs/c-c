package service

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/google/uuid"
	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

var (
	ErrGitHubOff       = errors.New("github app not configured")
	ErrBadLinkState    = errors.New("bad or expired github link state")
	ErrSpaceOutsideOrg = errors.New("space is not in this org")
	// ErrNotAPullURL: lo pegado no es la URL de una PR de GitHub.
	ErrNotAPullURL = errors.New("not a github pull request url")
	// ErrRepoNotInOrg: la PR es de un repo que la App de esta org no ve.
	ErrRepoNotInOrg = errors.New("that repository is not connected to this organization")
)

// GitHubConfig: lo que el servidor sabe de la App. Sin las dos, todo lo de
// GitHub contesta 503 (la postura de `RECORDINGS_ENABLED`).
//
// No hace falta la llave privada de la App para esto: instalar, recibir sus
// webhooks y comentar en las tareas sólo pide el slug (para la URL de
// instalación) y el secreto del webhook (para verificar lo que llega). La
// llave hará falta para escribir en GitHub.
type GitHubConfig struct {
	AppSlug       string
	WebhookSecret string
}

func (c GitHubConfig) Configured() bool { return c.AppSlug != "" && c.WebhookSecret != "" }

// linkStateTTL: lo que dura el enlace de instalar desde que se pide.
const linkStateTTL = 10 * time.Minute

// maxCommitsPerPush: los commits de un push que se leen. Un push de una rama
// vieja puede traer cientos, y ninguno vale cien comentarios.
const maxCommitsPerPush = 20

type GitHubService struct {
	repo *repository.GitHubRepository
	cfg  GitHubConfig
	hub  *events.Hub
	now  func() time.Time

	// Para escribir en GitHub (R6). Ver github_app.go.
	app     GitHubAppKey
	deploys *DeployService
	// requests: el aviso al dueño de una meta (fase 3 de la 606).
	requests   *RequestService
	deployRepo *repository.DeployRepository
	// Los runs del CI de los repos de la org (R9). nil = no se apuntan.
	runs *repository.ActivityRepository
	// La campana y a quién llamar (R9). nil = no suena.
	inbox  Notifier
	orgs   *repository.OrganizationRepository
	http   *http.Client
	async  bool
	mu     sync.Mutex
	tokens map[int64]installationToken
	locks  map[string]*sync.Mutex
	// gone: los commits que GitHub no conoce, para que el relleno de sus
	// carpetas no los vuelva a pedir (ver BackfillCommitDirs).
	gone map[string]bool
}

func NewGitHubService(repo *repository.GitHubRepository, cfg GitHubConfig, hub *events.Hub) *GitHubService {
	return NewGitHubServiceAt(repo, cfg, time.Now).withHub(hub)
}

// NewGitHubServiceAt: con otro reloj, para probar que un state caduca.
func NewGitHubServiceAt(repo *repository.GitHubRepository, cfg GitHubConfig, now func() time.Time) *GitHubService {
	return &GitHubService{
		repo: repo, cfg: cfg, now: now,
		http: &http.Client{Timeout: 10 * time.Second}, async: true,
		tokens: map[int64]installationToken{}, locks: map[string]*sync.Mutex{},
	}
}

func (s *GitHubService) withHub(hub *events.Hub) *GitHubService {
	s.hub = hub
	return s
}

func (s *GitHubService) Configured() bool { return s.cfg.Configured() }

// Status: lo de GitHub de la org. Con `superadmin`, también las instalaciones
// que nadie ató (ver GitHubUnboundInstallation).
func (s *GitHubService) Status(orgID string, superadmin bool) (*domain.GitHubStatusResponse, error) {
	out := &domain.GitHubStatusResponse{Configured: s.Configured(),
		Installations: []domain.GitHubInstallation{}, Repos: []domain.GitHubRepo{}}
	if !out.Configured {
		return out, nil
	}
	insts, repos, err := s.repo.ListForOrg(orgID)
	if err != nil {
		return nil, err
	}
	out.Installations, out.Repos = insts, repos
	if superadmin {
		if out.Unbound, err = s.repo.UnboundInstallations(); err != nil {
			return nil, err
		}
	}
	return out, nil
}

// Adopt ata a la org una instalación que llegó sin org. Sólo una que GitHub
// anunció, y sólo si sigue sin org: la que ya es de otra es
// ErrInstallationTaken, como en Setup. Quién puede, lo decide el handler.
func (s *GitHubService) Adopt(orgID string, installationID int64) error {
	if !s.Configured() {
		return ErrGitHubOff
	}
	if installationID <= 0 || !s.repo.InstallationExists(installationID) {
		return gorm.ErrRecordNotFound
	}
	return s.repo.BindInstallation(installationID, orgID)
}

// ─── Atar una instalación a una org ───────────────────────────────────────────
//
// GitHub manda al navegador de quien instaló a la URL de setup con el
// `installation_id` y el `state` que le dimos. El state va firmado y lleva la
// org: sin él, cualquiera podría atar una instalación a la org que quisiera.
// Y una instalación sólo se ata una vez (ErrInstallationTaken).

func (s *GitHubService) LinkURL(orgID string) (string, error) {
	if !s.Configured() {
		return "", ErrGitHubOff
	}
	return "https://github.com/apps/" + url.PathEscape(s.cfg.AppSlug) + "/installations/new?state=" +
		url.QueryEscape(s.signState(orgID, s.now().Add(linkStateTTL))), nil
}

func (s *GitHubService) stateMAC(orgID string, exp int64) string {
	mac := hmac.New(sha256.New, []byte(s.cfg.WebhookSecret))
	fmt.Fprintf(mac, "github-link:%s:%d", orgID, exp)
	return hex.EncodeToString(mac.Sum(nil))
}

func (s *GitHubService) signState(orgID string, exp time.Time) string {
	e := exp.Unix()
	return base64.RawURLEncoding.EncodeToString([]byte(orgID)) + "." + strconv.FormatInt(e, 10) + "." + s.stateMAC(orgID, e)
}

func (s *GitHubService) verifyState(state string) (string, error) {
	parts := strings.Split(state, ".")
	if len(parts) != 3 {
		return "", ErrBadLinkState
	}
	raw, err := base64.RawURLEncoding.DecodeString(parts[0])
	exp, err2 := strconv.ParseInt(parts[1], 10, 64)
	if err != nil || err2 != nil || len(raw) == 0 {
		return "", ErrBadLinkState
	}
	orgID := string(raw)
	if !hmac.Equal([]byte(parts[2]), []byte(s.stateMAC(orgID, exp))) || s.now().Unix() > exp {
		return "", ErrBadLinkState
	}
	return orgID, nil
}

func (s *GitHubService) Setup(installationID int64, state string) error {
	if !s.Configured() {
		return ErrGitHubOff
	}
	orgID, err := s.verifyState(state)
	if err != nil {
		return err
	}
	if installationID <= 0 {
		return ErrBadLinkState
	}
	return s.repo.BindInstallation(installationID, orgID)
}

// LinkRepo enlaza un repo de la org a un espacio de la misma org ("" = soltarlo).
func (s *GitHubService) LinkRepo(orgID, id string, req domain.UpdateGitHubRepoRequest) (*domain.GitHubRepo, error) {
	repo, err := s.repo.FindRepoInOrg(orgID, id)
	if err != nil {
		return nil, err
	}
	if req.SpaceID != "" && !s.repo.SpaceInOrg(req.SpaceID, orgID) {
		return nil, ErrSpaceOutsideOrg
	}
	showDocs := repo.ShowDocs
	if req.ShowDocs != nil {
		showDocs = *req.ShowDocs
	}
	if err := s.repo.LinkRepo(repo.ID, req.SpaceID, req.BareRefs, showDocs); err != nil {
		return nil, err
	}
	antes := *repo
	repo.SpaceID, repo.BareRefs, repo.ShowDocs = req.SpaceID, req.BareRefs, showDocs
	// Sus docs: desatado o apagado, la copia se borra; atado y encendido por
	// primera vez, se baja entera. Cambiar de espacio no la toca: es del repo.
	if repo.SpaceID == "" || !repo.ShowDocs {
		if antes.DocsSyncedAt != nil || antes.DocsTreeSha != "" {
			if err := s.repo.DropRepoDocs(repo.RepoID); err != nil {
				return nil, err
			}
			repo.DocsSyncedAt, repo.DocsState = nil, ""
		}
	} else if (antes.SpaceID == "" || !antes.ShowDocs) && s.CanRead() {
		// Sólo al atarlo o encenderlo. Si esa primera vez GitHub falla, queda
		// `error` en el repo y lo reintenta el siguiente push o el botón.
		s.syncRepoDocsLater(repo.RepoID)
	}
	// Las PRs que ya estaban abiertas, enlazadas como si acabaran de abrirse.
	// Sin esto, vincular un repo con veinte PRs en marcha dejaba el panel vacío
	// hasta que cada una recibiera su siguiente push.
	if repo.SpaceID != "" && (antes.SpaceID != repo.SpaceID || antes.BareRefs != repo.BareRefs) && s.CanRead() {
		if s.async {
			go s.logBackfill(repo)
		} else {
			s.logBackfill(repo)
		}
	}
	return repo, nil
}

func (s *GitHubService) logBackfill(repo *domain.GitHubRepo) {
	if n, err := s.BackfillPRs(repo); err != nil {
		lg.Warn(fmt.Sprintf("github: backfill of %s stopped after %d PRs: %v", repo.FullName, n, err))
	}
}

// BackfillPRs pasa las PRs abiertas de un repo vinculado por el mismo camino
// que un evento `opened` (`onPullRequest`): mismas reglas para saber a qué
// tarea van, misma línea en el hilo —una sola, por su clave—. Las 100 más
// recientes: una PR abierta más vieja que eso no es trabajo en marcha.
func (s *GitHubService) BackfillPRs(repo *domain.GitHubRepo) (int, error) {
	var prs []ghPR
	if err := s.asInstallation(repo.InstallationID, http.MethodGet,
		"/repos/"+repo.FullName+"/pulls?state=open&per_page=100", nil, &prs); err != nil {
		return 0, err
	}
	n := 0
	for _, pr := range prs {
		p := &ghPayload{Action: "opened", Number: pr.Number, PullRequest: pr}
		p.Repository.ID, p.Repository.FullName = repo.RepoID, repo.FullName
		if err := s.onPullRequest(p); err != nil {
			return n, err
		}
		n++
	}
	return n, nil
}

// pullURL: `https://github.com/{owner}/{repo}/pull/{n}` → repo y número. Lo
// de detrás del número (`/files`, `#discussion…`) se ignora: es la misma PR.
func pullURL(raw string) (string, int, bool) {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil || u.Scheme != "https" || !strings.EqualFold(u.Host, "github.com") {
		return "", 0, false
	}
	parts := strings.Split(strings.Trim(u.Path, "/"), "/")
	if len(parts) < 4 || parts[2] != "pull" || parts[0] == "" || parts[1] == "" {
		return "", 0, false
	}
	n, err := strconv.Atoi(parts[3])
	if err != nil || n <= 0 {
		return "", 0, false
	}
	return parts[0] + "/" + parts[1], n, true
}

// Task: la tarea a la que se quiere enlazar una PR (ver `LinkPRByURL`).
func (s *GitHubService) Task(id string) (*domain.Item, error) { return s.repo.FindTask(id) }

// LinkPRByURL enlaza a mano una PR a una tarea, pegando su URL. Para la PR que
// no nombra la tarea en ningún sitio. El repo tiene que ser de la org de la
// tarea —uno que su App ve—: pegar la URL de un repo ajeno no puede servir
// para que cac lo lea con el token de otra.
func (s *GitHubService) LinkPRByURL(item *domain.Item, raw string) (*domain.TaskGitLink, error) {
	full, number, ok := pullURL(raw)
	if !ok {
		return nil, ErrNotAPullURL
	}
	if !s.CanRead() {
		return nil, ErrGitHubOff
	}
	repo, err := s.repo.FindRepoByName(item.OrgID, full)
	if err != nil {
		return nil, ErrRepoNotInOrg
	}
	var pr ghPR
	if err := s.asInstallation(repo.InstallationID, http.MethodGet,
		fmt.Sprintf("/repos/%s/pulls/%d", repo.FullName, number), nil, &pr); err != nil {
		return nil, err
	}
	state := domain.PRStateOf(pr.State, pr.Draft, pr.Merged || pr.MergedAt != nil)
	link := &domain.TaskGitLink{
		OrgID: item.OrgID, ItemID: item.ID, RepoID: repo.RepoID, RepoFullName: repo.FullName,
		Kind: domain.GitLinkPR, Key: strconv.Itoa(number), Title: firstLine(pr.Title),
		HTMLURL: safeURL(pr.HTMLURL), AuthorLogin: pr.User.Login, State: state,
		HeadBranch: pr.Head.Ref, BaseBranch: pr.Base.Ref, HeadSha: pr.Head.Sha,
		Via: domain.GitViaManual, MergedAt: pr.MergedAt, GitHubUpdatedAt: pr.UpdatedAt,
		OccurredAt: pr.CreatedAt,
	}
	if link.OccurredAt.IsZero() {
		link.OccurredAt = s.now().UTC()
	}
	if _, err := s.repo.UpsertGitLink(link); err != nil {
		return nil, err
	}
	key := fmt.Sprintf("gh:pr:%d:%d:", repo.RepoID, number)
	if err := s.addLine(item, key+"opened", fmt.Sprintf("PR #%d linked: [%s](%s) · @%s · %s",
		number, mdText(pr.Title), safeURL(pr.HTMLURL), pr.User.Login, repo.FullName)); err != nil {
		return nil, err
	}
	s.publishGit(item)
	return link, nil
}

// ─── Webhooks ─────────────────────────────────────────────────────────────────

// VerifySignature: `X-Hub-Signature-256` sobre los bytes **crudos** del cuerpo.
// Verificar sobre un JSON re-serializado daría por mala una firma buena (y al
// revés no hay forma segura de hacerlo).
func (s *GitHubService) VerifySignature(body []byte, header string) bool {
	if !s.Configured() || !strings.HasPrefix(header, "sha256=") {
		return false
	}
	mac := hmac.New(sha256.New, []byte(s.cfg.WebhookSecret))
	mac.Write(body)
	want := "sha256=" + hex.EncodeToString(mac.Sum(nil))
	return hmac.Equal([]byte(header), []byte(want))
}

type ghRepoRef struct {
	ID       int64  `json:"id"`
	FullName string `json:"full_name"`
	// DefaultBranch: sólo en el repo de un push. De donde salen los docs.
	DefaultBranch string `json:"default_branch"`
}

// ghPR es una PR tal como la cuentan el webhook (`pull_request`) y la API de
// listado (`GET /repos/{repo}/pulls`): la misma forma, así que el relleno al
// vincular un repo pasa por el mismo camino que un evento (`onPullRequest`).
type ghPR struct {
	// Number viene en la API; en el webhook va arriba (`ghPayload.Number`).
	Number    int        `json:"number"`
	Title     string     `json:"title"`
	Body      string     `json:"body"`
	HTMLURL   string     `json:"html_url"`
	State     string     `json:"state"`
	Draft     bool       `json:"draft"`
	Merged    bool       `json:"merged"`
	MergedAt  *time.Time `json:"merged_at"`
	CreatedAt time.Time  `json:"created_at"`
	UpdatedAt *time.Time `json:"updated_at"`
	User      struct {
		Login string `json:"login"`
	} `json:"user"`
	// MergedBy: quien la fusionó; nulo mientras no está fusionada.
	MergedBy *struct {
		Login string `json:"login"`
	} `json:"merged_by"`
	Head struct {
		Ref string `json:"ref"`
		Sha string `json:"sha"`
	} `json:"head"`
	Base struct {
		Ref string `json:"ref"`
	} `json:"base"`
}

func (pr ghPR) mergedBy() string {
	if pr.MergedBy == nil {
		return ""
	}
	return pr.MergedBy.Login
}

type ghPayload struct {
	Action       string `json:"action"`
	Installation struct {
		ID      int64 `json:"id"`
		Account struct {
			Login string `json:"login"`
		} `json:"account"`
	} `json:"installation"`
	Repositories        []ghRepoRef `json:"repositories"`
	RepositoriesAdded   []ghRepoRef `json:"repositories_added"`
	RepositoriesRemoved []ghRepoRef `json:"repositories_removed"`
	Repository          ghRepoRef   `json:"repository"`
	// Ref: en un push, `refs/heads/<rama>`; en `create`/`delete`, la rama a
	// secas, con `RefType`.
	Ref string `json:"ref"`
	// After: el commit en el que queda la rama tras un push. Es lo que se
	// construye en un servicio con build en el servidor.
	After  string `json:"after"`
	Pusher struct {
		Name string `json:"name"`
	} `json:"pusher"`
	RefType string `json:"ref_type"`
	Created bool   `json:"created"`
	Deleted bool   `json:"deleted"`
	Commits []struct {
		ID        string    `json:"id"`
		Message   string    `json:"message"`
		URL       string    `json:"url"`
		Timestamp time.Time `json:"timestamp"`
		Author    struct {
			Name     string `json:"name"`
			Username string `json:"username"`
		} `json:"author"`
		// Los ficheros que tocó: de aquí sale quién cambió cada .md del
		// repo y cuándo, sin preguntárselo a GitHub (ver docsOnPush).
		Added    []string `json:"added"`
		Modified []string `json:"modified"`
		// Removed: con los otros dos, qué artefacto lleva (ver commitDirsOnPush).
		Removed []string `json:"removed"`
	} `json:"commits"`
	WorkflowRun struct {
		ID           int64      `json:"id"`
		RunNumber    int        `json:"run_number"`
		RunAttempt   int        `json:"run_attempt"`
		Name         string     `json:"name"`
		Status       string     `json:"status"`
		Conclusion   string     `json:"conclusion"`
		Event        string     `json:"event"`
		Path         string     `json:"path"`
		HeadSha      string     `json:"head_sha"`
		HeadBranch   string     `json:"head_branch"`
		HTMLURL      string     `json:"html_url"`
		CreatedAt    time.Time  `json:"created_at"`
		UpdatedAt    time.Time  `json:"updated_at"`
		RunStartedAt *time.Time `json:"run_started_at"`
		Actor        struct {
			Login string `json:"login"`
		} `json:"actor"`
		// TriggeringActor: en un re-run, quien lo relanzó; `actor` sigue siendo
		// el del push original.
		TriggeringActor struct {
			Login string `json:"login"`
		} `json:"triggering_actor"`
		HeadCommit struct {
			Message string `json:"message"`
		} `json:"head_commit"`
	} `json:"workflow_run"`
	Number      int  `json:"number"`
	PullRequest ghPR `json:"pull_request"`
	// Release: el evento `release` (ver onRelease).
	Release ghRelease `json:"release"`
}

// Handle procesa una entrega ya verificada.
//
// Una reentrega de GitHub (o la misma entrega dos veces) no duplica nada, y
// no hace falta apuntar las entregas para eso: guardar instalaciones y repos
// es idempotente, y cada línea en una tarea lleva su `SourceKey`, que la base
// no deja escribir dos veces.
func (s *GitHubService) Handle(event string, body []byte) error {
	return s.handle(event, body)
}

func (s *GitHubService) handle(event string, body []byte) error {
	var p ghPayload
	if err := json.Unmarshal(body, &p); err != nil {
		return err
	}
	switch event {
	case "installation":
		if p.Action == "deleted" {
			return s.repo.DeleteInstallation(p.Installation.ID)
		}
		if err := s.repo.UpsertInstallation(p.Installation.ID, p.Installation.Account.Login); err != nil {
			return err
		}
		for _, r := range p.Repositories {
			if err := s.repo.UpsertRepo(p.Installation.ID, r.ID, r.FullName); err != nil {
				return err
			}
		}
	case "installation_repositories":
		for _, r := range p.RepositoriesAdded {
			if err := s.repo.UpsertRepo(p.Installation.ID, r.ID, r.FullName); err != nil {
				return err
			}
		}
		for _, r := range p.RepositoriesRemoved {
			if err := s.repo.DeleteRepo(r.ID); err != nil {
				return err
			}
		}
	case "push":
		// Un dato de más: si no se guarda, el relleno lo pregunta después, y
		// el enlace del commit a su tarea, los docs y los despliegues no
		// pueden caer por esto.
		if err := s.commitDirsOnPush(&p); err != nil {
			lg.Warn("github: commit dirs on push: " + err.Error())
		}
		s.docsOnPush(&p)
		s.deploysOnPush(&p)
		return s.onPush(&p)
	case "pull_request":
		return s.onPullRequest(&p)
	// Una rama creada o borrada desde la web de GitHub, sin push. Opcional en
	// la App (los permisos no cambian): el push ya trae `created`/`deleted`.
	case "create", "delete":
		return s.onBranchEvent(event, &p)
	case "workflow_run":
		return s.onWorkflowRun(&p)
	// Una release publicada: qué commits lleva, para saber qué salió.
	// Hay que suscribir el evento en la App (Permissions & events → Release).
	case "release":
		return s.onRelease(&p)
	}
	return nil
}

func (s *GitHubService) linkedRepo(id int64) *domain.GitHubRepo {
	repo, err := s.repo.FindRepo(id)
	if err != nil || repo.OrgID == "" || repo.SpaceID == "" {
		return nil
	}
	return repo
}

// orgRepo: el repo si es de alguna org, enlazado a un espacio o no. Es la
// puerta de lo que no comenta en tareas (los runs del CI): un repo que la
// instalación deja ver pero que nadie ha atado no es de nadie, y lo suyo se
// ignora en silencio.
func (s *GitHubService) orgRepo(id int64) *domain.GitHubRepo {
	repo, err := s.repo.FindRepo(id)
	if err != nil || repo.OrgID == "" {
		return nil
	}
	return repo
}

// branchOfRef: la rama de un `ref` de push. Vacío para una etiqueta: una
// etiqueta no es trabajo en curso de ninguna tarea.
func branchOfRef(ref string) string {
	if b, ok := strings.CutPrefix(ref, "refs/heads/"); ok {
		return b
	}
	return ""
}

// resolve: las tareas que nombran unas referencias, sin repetir y sólo de la
// org del repo. Con `suffixes`, un folio de una rama prueba también los
// sufijos de su slug (`feature-beta-api-7` → `beta-api`, `api`): en una rama el
// slug va pegado al prefijo de la convención de cada equipo.
func (s *GitHubService) resolve(repo *domain.GitHubRepo, refs []domain.TaskRef, suffixes bool) []*domain.Item {
	var out []*domain.Item
	seen := map[string]bool{}
	for _, ref := range refs {
		candidatos := []domain.TaskRef{ref}
		if suffixes && ref.Slug != "" {
			candidatos = nil
			for _, slug := range domain.SlugSuffixes(ref.Slug) {
				candidatos = append(candidatos, domain.TaskRef{Slug: slug, Seq: ref.Seq})
			}
		}
		for _, c := range candidatos {
			item, err := s.repo.FindRefTarget(repo.OrgID, repo.SpaceID, c)
			if err != nil {
				continue
			}
			if !seen[item.ID] {
				seen[item.ID] = true
				out = append(out, item)
			}
			break
		}
	}
	return out
}

// publishGit avisa a la pantalla de que cambió lo enlazado a una tarea.
func (s *GitHubService) publishGit(item *domain.Item) {
	if s.hub != nil {
		s.hub.Publish(events.Event{Type: "task:git", OrgID: item.OrgID,
			Data: map[string]string{"listId": item.ListID, "taskId": item.ID}})
	}
}

// onPush: la rama del push y sus commits.
//
//   - La rama que nombra una tarea queda enlazada a ella (sin comentario: es
//     el panel el que la enseña).
//   - Cada commit se enlaza a las tareas que nombra su mensaje **y** a las de
//     su rama. Comenta, como siempre, sólo donde lo nombra el mensaje: un
//     commit en una rama `cac-12-…` no escribe en el hilo de la 12 por cada
//     push, que es justo el ruido que el panel viene a quitar.
//   - Un push que borra la rama la marca como borrada.
func (s *GitHubService) onPush(p *ghPayload) error {
	repo := s.linkedRepo(p.Repository.ID)
	if repo == nil {
		return nil
	}
	branch := branchOfRef(p.Ref)
	if p.Deleted {
		return s.branchDeleted(repo, branch)
	}
	porRama := s.resolve(repo, domain.ExtractBranchRefs(branch, repo.BareRefs), true)
	tocadas := map[string]*domain.Item{}
	now := time.Now().UTC()
	for _, item := range porRama {
		changed, err := s.repo.UpsertGitLink(&domain.TaskGitLink{
			OrgID: item.OrgID, ItemID: item.ID, RepoID: repo.RepoID, RepoFullName: repo.FullName,
			Kind: domain.GitLinkBranch, Key: branch, State: domain.BranchActive,
			HTMLURL: "https://github.com/" + repo.FullName + "/tree/" + branch,
			Via:     domain.GitViaBranch, OccurredAt: now,
		})
		if err != nil {
			return err
		}
		if changed {
			tocadas[item.ID] = item
		}
	}
	commits := p.Commits
	if len(commits) > maxCommitsPerPush {
		commits = commits[:maxCommitsPerPush]
	}
	for _, c := range commits {
		if !domain.ValidSha(c.ID) {
			continue
		}
		who := c.Author.Username
		if who != "" {
			who = "@" + who
		} else {
			who = c.Author.Name
		}
		porTexto := s.resolve(repo, domain.ExtractTaskRefs(c.Message, repo.BareRefs), false)
		line := fmt.Sprintf("`%s` [%s](%s) · %s · %s", c.ID[:7], mdText(firstLine(c.Message)), safeURL(c.URL), who, repo.FullName)
		when := c.Timestamp
		if when.IsZero() {
			when = now
		}
		enlazar := func(item *domain.Item, via string) error {
			changed, err := s.repo.UpsertGitLink(&domain.TaskGitLink{
				OrgID: item.OrgID, ItemID: item.ID, RepoID: repo.RepoID, RepoFullName: repo.FullName,
				Kind: domain.GitLinkCommit, Key: c.ID, Title: firstLine(c.Message),
				HTMLURL: safeURL(c.URL), AuthorLogin: c.Author.Username, HeadBranch: branch,
				Via: via, OccurredAt: when,
			})
			if changed {
				tocadas[item.ID] = item
			}
			return err
		}
		porTextoID := map[string]bool{}
		for _, item := range porTexto {
			porTextoID[item.ID] = true
			if err := enlazar(item, domain.GitViaText); err != nil {
				return err
			}
			if err := s.addLine(item, "gh:push:"+c.ID, line); err != nil {
				return err
			}
		}
		for _, item := range porRama {
			if porTextoID[item.ID] {
				continue
			}
			if err := enlazar(item, domain.GitViaBranch); err != nil {
				return err
			}
		}
	}
	for _, item := range tocadas {
		s.publishGit(item)
	}
	return nil
}

// branchDeleted marca la rama como borrada en las tareas que la tenían.
func (s *GitHubService) branchDeleted(repo *domain.GitHubRepo, branch string) error {
	if branch == "" {
		return nil
	}
	links, err := s.repo.MarkBranchDeleted(repo.RepoID, branch)
	if err != nil {
		return err
	}
	for _, l := range links {
		s.publishGit(&domain.Item{BaseModel: domain.BaseModel{ID: l.ItemID}, OrgID: l.OrgID})
	}
	return nil
}

// onBranchEvent: `create` o `delete` de una rama desde la web de GitHub.
func (s *GitHubService) onBranchEvent(event string, p *ghPayload) error {
	if p.RefType != "branch" {
		return nil
	}
	repo := s.linkedRepo(p.Repository.ID)
	if repo == nil {
		return nil
	}
	if event == "delete" {
		return s.branchDeleted(repo, p.Ref)
	}
	return s.onPush(&ghPayload{Repository: p.Repository, Ref: "refs/heads/" + p.Ref, Created: true})
}

// prActions: las acciones que cambian algo que el panel enseña. Las demás
// (etiquetas, revisores, asignaciones) no tocan rama, título ni estado.
var prActions = map[string]bool{
	"opened": true, "edited": true, "synchronize": true, "ready_for_review": true,
	"converted_to_draft": true, "reopened": true, "closed": true,
}

// onPullRequest enlaza la PR a las tareas que nombra su título o su cuerpo **y**
// a las de su rama, y mantiene su estado al día en el panel.
//
// En el hilo deja dos líneas como mucho: una al enlazarse y otra al
// fusionarse. Antes escribía una por cada cambio de estado; con el panel siempre
// al día, el hilo sólo tiene que contar que el trabajo empezó y que llegó.
func (s *GitHubService) onPullRequest(p *ghPayload) error {
	if !prActions[p.Action] {
		return nil
	}
	repo := s.linkedRepo(p.Repository.ID)
	if repo == nil {
		return nil
	}
	pr := p.PullRequest
	state := domain.PRStateOf(pr.State, pr.Draft, pr.Merged)
	porTexto := s.resolve(repo, domain.ExtractTaskRefs(pr.Title+"\n"+pr.Body, repo.BareRefs), false)
	porRama := s.resolve(repo, domain.ExtractBranchRefs(pr.Head.Ref, repo.BareRefs), true)
	targets := map[string]string{}
	var orden []*domain.Item
	for _, it := range porTexto {
		targets[it.ID] = domain.GitViaText
		orden = append(orden, it)
	}
	for _, it := range porRama {
		if _, ya := targets[it.ID]; !ya {
			targets[it.ID] = domain.GitViaBranch
			orden = append(orden, it)
		}
	}
	occurred := pr.CreatedAt
	if occurred.IsZero() {
		occurred = time.Now().UTC()
	}
	var marked []markedPiece
	// Marcada una pieza, el pedido no se pierde si una posterior falla.
	defer func() { s.askLauncherMerged(marked, p.Number, pr) }()
	for _, item := range orden {
		changed, err := s.repo.UpsertGitLink(&domain.TaskGitLink{
			OrgID: item.OrgID, ItemID: item.ID, RepoID: repo.RepoID, RepoFullName: repo.FullName,
			Kind: domain.GitLinkPR, Key: strconv.Itoa(p.Number), Title: firstLine(pr.Title),
			HTMLURL: safeURL(pr.HTMLURL), AuthorLogin: pr.User.Login, State: state,
			HeadBranch: pr.Head.Ref, BaseBranch: pr.Base.Ref, HeadSha: pr.Head.Sha,
			Via: targets[item.ID], MergedAt: pr.MergedAt, MergedByLogin: pr.mergedBy(),
			GitHubUpdatedAt: pr.UpdatedAt, OccurredAt: occurred,
		})
		if err != nil {
			return err
		}
		if state == domain.PRStateMerged && changed {
			if m, ok := s.launcherMerged(item, pr); ok {
				marked = append(marked, m)
			}
		}
		// Una línea al enlazarse —la clave `:opened` hace que sea una sola,
		// llegue por la acción que llegue— y otra al fusionarse.
		key := fmt.Sprintf("gh:pr:%d:%d:", repo.RepoID, p.Number)
		line := fmt.Sprintf("PR #%d %s: [%s](%s) · @%s · %s", p.Number, "opened",
			mdText(pr.Title), safeURL(pr.HTMLURL), pr.User.Login, repo.FullName)
		if err := s.addLine(item, key+"opened", line); err != nil {
			return err
		}
		if state == domain.PRStateMerged {
			merged := fmt.Sprintf("PR #%d merged: [%s](%s) · @%s · %s", p.Number,
				mdText(pr.Title), safeURL(pr.HTMLURL), pr.User.Login, repo.FullName)
			if err := s.addLine(item, key+"merged", merged); err != nil {
				return err
			}
		}
		if changed {
			s.publishGit(item)
		}
	}
	return nil
}

// addLine deja una línea de sistema en una tarea, una sola vez por procedencia.
func (s *GitHubService) addLine(item *domain.Item, source, line string) error {
	created, err := s.repo.AddSourcedComment(newSourcedComment(item.ID, source, line))
	if err != nil {
		return err
	}
	if created && s.hub != nil {
		s.hub.Publish(events.Event{Type: "task:comment", OrgID: item.OrgID,
			Data: map[string]string{"listId": item.ListID, "taskId": item.ID}})
	}
	return nil
}

// comment deja la línea en cada tarea que nombre el texto, una sola vez por
// tarea y procedencia. Lo que no resuelve se descarta sin más; y sólo se busca
// dentro de la org del repo (`FindRefTarget`).
func (s *GitHubService) comment(repo *domain.GitHubRepo, text, source, line string) error {
	for _, ref := range domain.ExtractTaskRefs(text, repo.BareRefs) {
		item, err := s.repo.FindRefTarget(repo.OrgID, repo.SpaceID, ref)
		if err != nil {
			continue
		}
		created, err := s.repo.AddSourcedComment(newSourcedComment(item.ID, source, line))
		if err != nil {
			return err
		}
		if created && s.hub != nil {
			s.hub.Publish(events.Event{Type: "task:comment", OrgID: item.OrgID,
				Data: map[string]string{"listId": item.ListID, "taskId": item.ID}})
		}
	}
	return nil
}

// newSourcedComment: una línea de sistema, **interna**. Lo que pasa en el
// código del equipo no es asunto del cliente aunque la tarea la vea él: sus
// mensajes de commit no van a su hilo. Por eso no es `newSystemComment`, que
// es pública a propósito.
func newSourcedComment(itemID, source, body string) *domain.ItemComment {
	c := &domain.ItemComment{
		ItemID:     itemID,
		Kind:       domain.CommentKindSystem,
		Visibility: domain.VisibilityInternal,
		Body:       body,
		SourceKey:  source,
	}
	c.ID = uuid.NewString()
	return c
}

func firstLine(s string) string {
	line, _, _ := strings.Cut(strings.TrimSpace(s), "\n")
	if r := []rune(line); len(r) > 120 {
		line = string(r[:120]) + "…"
	}
	return line
}

// mdText: lo que va dentro de `[…]` en markdown, sin cerrar el enlace antes.
func mdText(s string) string {
	return strings.NewReplacer("[", "(", "]", ")", "\n", " ").Replace(s)
}

// safeURL: sólo enlaces a GitHub. Lo que llega va firmado por GitHub, pero un
// `javascript:` en un comentario no se pinta nunca.
func safeURL(u string) string {
	if strings.HasPrefix(u, "https://github.com/") {
		return strings.NewReplacer("(", "%28", ")", "%29", " ", "%20").Replace(u)
	}
	return "https://github.com/"
}
