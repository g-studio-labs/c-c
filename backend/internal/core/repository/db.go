package repository

import (
	"errors"
	"fmt"
	"io"
	"log"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

var DATABASE *gorm.DB

type contextKey string

const (
	UserContextKey   contextKey = "user"
	AccessRefreshKey contextKey = "refresh"
	// El servidor cuyo agente se autenticó. Ver middleware.AgentTokenMiddleware.
	AgentServerContextKey contextKey = "agent-server"
)

// DBLogger is gorm's default one, except that slow and failed queries are
// written with placeholders: their values are what people wrote (messages,
// comments, emails) and more people read the logs than should read those.
func DBLogger(out io.Writer) logger.Interface {
	return logger.New(log.New(out, "\r\n", log.LstdFlags), logger.Config{
		SlowThreshold:        200 * time.Millisecond,
		LogLevel:             logger.Warn,
		Colorful:             true,
		ParameterizedQueries: true,
	})
}

func DBConnection() {
	dsn := GetEnv("DATABASE_URL", "")
	// Redacted, because this line prints on every boot and the DSN carries the
	// database password — the same leak already fixed in LoadEnv, in a second
	// place. Which host and database were picked is the part worth logging, and
	// it is the part that answers "why is this pointing at production?".
	// Sin el destino: ni host, ni usuario, ni base. El 6-oct-2026 se decidió
	// que el arranque no imprima **ningún** valor de configuración, ni tapado:
	// los logs del clúster los lee más gente que la que debería saber dónde vive
	// la base y con qué usuario se entra. Sólo de dónde salió.
	if dsn != "" {
		lg.Info("DB: connecting with DATABASE_URL")
	} else {
		lg.Info("DB: connecting with the DB_* variables")
	}
	if dsn == "" {
		dsn = buildDSN()
	}

	var db *gorm.DB
	var err error

	maxRetries := 10
	for i := range maxRetries {
		db, err = gorm.Open(postgres.Open(dsn), &gorm.Config{Logger: DBLogger(os.Stdout)})
		if err == nil {
			break
		}
		fmt.Printf("DB connection attempt %d/%d failed: %v\n", i+1, maxRetries, err)
		time.Sleep(3 * time.Second)
	}
	if err != nil {
		panic("failed to connect to database: " + err.Error())
	}

	// Bound connection age so pooled sockets don't go stale behind an idle LB /
	// NAT / conntrack timeout (a half-open conn would hang the next query).
	if sqlDB, dberr := db.DB(); dberr == nil {
		sqlDB.SetMaxOpenConns(20)
		sqlDB.SetMaxIdleConns(10)
		sqlDB.SetConnMaxIdleTime(5 * time.Minute)
		sqlDB.SetConnMaxLifetime(30 * time.Minute)
	}

	// Antes de `AutoMigrate` a propósito: convierte los rangos de texto a número
	// para que el cambio de tipo que viene detrás sea posible. Ver rank_migration.go.
	migrateRanks(db)
	// Y la última huella del widget, que ya no lee nadie. Ver widget_migration.go.
	dropWidgetColumns(db)
	// Y con qué vía se creó cada mensaje, rellenada una vez. Ver created_via_migration.go.
	addCreatedVia(db)

	if err := db.AutoMigrate(
		&domain.User{},
		&domain.Organization{},
		&domain.OrgMembership{},
		&domain.OrgInvitation{},
		&domain.AccountLink{},
		&domain.Post{},
		&domain.PostComment{},
		&domain.PostAttachment{},
		&domain.PostRead{},
		&domain.SearchMiss{},
		&domain.AgentCall{},
		&domain.GraphLink{},
		&domain.TaskExternalKey{},
		&domain.ExternalRef{},
		&domain.SpaceKeyAlias{},
		&domain.Server{},
		&domain.Collection{},
		&domain.CollectionNode{},
		&domain.CollectionShare{},
		&domain.SpaceFollower{},
		&domain.SpaceMute{},
		&domain.ReportProject{},
		&domain.Report{},
		&domain.ReportComment{},
		&domain.ReportImage{},
		&domain.TelemetryEvent{},
		&domain.TelemetryDevice{},
		&domain.ServerIntegration{},
		&domain.ProvisioningRun{},
		&domain.ProvisioningRequest{},
		&domain.ServerTemplate{},
		&domain.ServerTemplateVersion{},
		&domain.ServerConfigVersion{},
		&domain.Deployable{},
		&domain.Deployment{},
		&domain.ImageBuild{},
		&domain.BackupTarget{},
		&domain.Backup{},
		&domain.BackupRecipient{},
		&domain.GitHubInstallation{},
		&domain.GitHubRepo{},
		&domain.RepoDoc{},
		&domain.WorkflowRun{},
		&domain.DeployableSecretRef{},
		&domain.SecretRotation{},
		&domain.PersonalAccessToken{},
		&domain.RefreshSession{},
		&domain.DesktopSignInRequest{},
		&domain.LinkedPC{},
		&domain.PCMessage{},
		&domain.PCSession{},
		&domain.PCLink{},
		&domain.TaskSpace{},
		&domain.TaskFolder{},
		&domain.TaskList{},
		&domain.TaskStatus{},
		&domain.Task{},
		&domain.TaskTag{},
		&domain.TaskTagLink{},
		&domain.ItemAssignee{},
		&domain.ItemAgentAssignee{},
		&domain.ItemBlock{},
		&domain.ItemWatcher{},
		&domain.Notification{},
		&domain.UserEvent{},
		&domain.UserEventHead{},
		&domain.NotificationPrefs{},
		&domain.PushSubscription{},
		&domain.TaskComment{},
		&domain.TaskAttachment{},
		&domain.Doc{},
		&domain.DocTab{},
		&domain.DocVersion{},
		&domain.Decision{},
		&domain.DocAttachment{},
		&domain.Note{},
		&domain.NoteAttachment{},
		&domain.NoteRevision{},
		// Conversations. Their own tables rather than a shared one, so a query
		// written against a space's channel cannot return a private message —
		// see domain/dm.go.
		&domain.DMConversation{},
		&domain.DMMessage{},
		&domain.DMAttachment{},
		&domain.DMRead{},
		&domain.ChatMessage{},
		&domain.ChatRead{},
		&domain.ChatAttachment{},
		&domain.SpaceAgent{},
		// Las reacciones de los chats, una tabla para todos (domain/reaction.go).
		&domain.ChatReaction{},
		// The unified model. See item_migration.go.
		&domain.Item{},
		&domain.ItemComment{},
		&domain.ItemAttachment{},
		&domain.MeetingReminder{}, &domain.MeetingExclusion{},
		// Grabar la llamada: una fila por grabación, una por pista. Ver
		// domain/recording.go.
		&domain.Recording{}, &domain.RecordingTrack{},
		// Llamar con gente de fuera (W3). Ver domain/call_invite.go.
		&domain.CallInvite{}, &domain.CallGuest{},
		// Las llamadas, guardadas (ver domain/call_session.go).
		&domain.CallSession{}, &domain.CallSessionParticipant{}, &domain.CallMessage{},
		// Los timbres que suenan, para decir a quien llama que contestaron
		// (command-and-control-588). Ver domain/voice_ring_open.go.
		&domain.OpenRing{},
		// Las páginas de documentación (ver domain/doc_page.go).
		&domain.DocPage{}, &domain.DocPageVersion{}, &domain.DocSection{}, &domain.DecisionLink{},
		// Los enlaces que comparten una página (ver domain/doc_share.go).
		&domain.DocShare{},
		// Lo que se contesta a una página compartida (command-and-control-577).
		&domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocShareResponder{}, &domain.DocPointMessageFile{},
		// Los pedidos de los agentes a una persona (ver domain/request.go).
		&domain.Request{}, &domain.RequestVersion{},
		// El mapa de autoridad y lo que los agentes hicieron solos
		// (command-and-control-605). Ver domain/authority.go.
		&domain.AuthorityRule{}, &domain.ActionRecord{},
		// Las metas y su registro de sólo agregar (command-and-control-606).
		&domain.Goal{}, &domain.GoalEntry{},
		// El brief de la mañana, uno por persona y día (command-and-control-601).
		&domain.DayBrief{},
		// Lo que mordió, atado a servidores y áreas (command-and-control-289).
		&domain.Incident{}, &domain.IncidentServer{}, &domain.IncidentArea{}, &domain.IncidentCommit{}, &domain.IncidentGuard{},
		// Lo que GitHub tiene enlazado a cada tarea (ver domain/github.go).
		&domain.TaskGitLink{},
		// Las releases y sus commits: «¿esto ya salió?» (ver domain/release.go).
		&domain.Release{}, &domain.ReleaseCommit{},
		// Qué carpetas toca cada commit: qué artefacto lleva (command-and-control-526).
		&domain.CommitDirs{},
		// Las fuentes de cada espacio (ver domain/space_source.go).
		&domain.SpaceSource{}, &domain.CerebroHook{},
		// Organization skills and their immutable versions.
		&domain.OrgSkill{}, &domain.OrgSkillVersion{},
		// Lo fijado en cada espacio (ver domain/pin.go).
		&domain.Pin{},
		// Basecamp (ver domain/basecamp.go, command-and-control-516).
		&domain.BasecampConnection{}, &domain.BasecampProject{}, &domain.BasecampPerson{},
		&domain.BasecampLink{}, &domain.BasecampEvent{}, &domain.BasecampOAuthState{}, &domain.BasecampAssignment{},
		&domain.BasecampThread{}, &domain.BasecampBackfillRun{}, &domain.BasecampCatchup{},
	); err != nil {
		panic("failed to run migrations: " + err.Error())
	}
	// An earlier revision of the model asked GORM for a unique index on the
	// idempotency key alone. That collides on the second task without a key —
	// which is every task — so drop it if a database already got it.
	if err := db.Exec(`DROP INDEX IF EXISTS idx_task_idem`).Error; err != nil {
		lg.Error("dropping the bad idempotency index: " + err.Error())
	}

	// A partial unique index: only rows that actually carry a key participate, so
	// the empty value every other task has doesn't collide. GORM's tags can't
	// express the WHERE clause, hence the raw statement.
	if err := db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_tasks_idempotency
		ON tasks (list_id, idempotency_key) WHERE idempotency_key <> ''`).Error; err != nil {
		lg.Error("idempotency index: " + err.Error())
	}

	// Un solo deploy vivo por servicio, y un aviso del CI una sola vez. Ver
	// deploy.go: están ahí para que las pruebas monten los mismos.
	if err := EnsureDeployIndexes(db); err != nil {
		lg.Error("deploy indexes: " + err.Error())
	}
	// El muro se lee siempre por clase, audiencia y org, de lo más nuevo atrás.
	if err := db.Exec(`CREATE INDEX IF NOT EXISTS idx_posts_wall
		ON posts (kind, audience, org_id, created_at DESC)`).Error; err != nil {
		lg.Error("post indexes: " + err.Error())
	}
	// Un correo, una cuenta. Ver account.go.
	if err := EnsureUserIndexes(db); err != nil {
		lg.Error("user indexes: " + err.Error())
	}
	// Los resueltos de «Por atender» se paginan por fecha de cierre. Ver request.go.
	if err := EnsureRequestIndexes(db); err != nil {
		lg.Error("request indexes: " + err.Error())
	}
	// La semilla del mapa no duplica, y una regla la reemplaza una sola.
	if err := EnsureAuthorityIndexes(db); err != nil {
		lg.Error("authority indexes: " + err.Error())
	}
	// Un solo backup vivo por base. Ver backup.go.
	if err := EnsureBackupIndexes(db); err != nil {
		lg.Error("backup indexes: " + err.Error())
	}

	// La búsqueda de texto completo de la documentación. Ver search_index.go.
	if err := EnsureSearchIndexes(db); err != nil {
		lg.Error("search indexes: " + err.Error())
	} else {
		// Por tandas y sin esperarlo: ver BackfillCommentOrgs.
		go func() {
			if _, err := BackfillCommentOrgs(db, commentOrgBatch); err != nil {
				lg.Error("comment organizations: " + err.Error())
			}
		}()
	}

	// Semantic search vectors, only where the vector extension exists. See
	// search_embeddings.go.
	if !SemanticSearchOff() {
		if err := EnsureSearchEmbeddings(db); err != nil {
			lg.Error("search embeddings: " + err.Error())
		}
	}

	// Un commit o una PR comenta una tarea una sola vez. Ver github.go.
	if err := EnsureGitHubIndexes(db); err != nil {
		lg.Error("github indexes: " + err.Error())
	}
	if err := EnsureReleaseIndexes(db); err != nil {
		lg.Error("release indexes: " + err.Error())
	}

	// Una decisión escrita desde un comentario se escribe una sola vez.
	//
	// El registro es append-only: no hay borrar, así que un reintento que dejara
	// dos entradas idénticas dejaría dos para siempre. Parcial por lo mismo que
	// el de arriba: las decisiones escritas en la propia pestaña no traen
	// comentario y no pueden colisionar entre ellas.
	if err := db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_decisions_comment
		ON decisions (origin_comment_id) WHERE origin_comment_id <> ''`).Error; err != nil {
		lg.Error("decision comment index: " + err.Error())
	}

	// La sala general es una por organización. Ver space_unique.go.
	if err := EnsureGeneralSpaceIndex(db); err != nil {
		lg.Error("general space index: " + err.Error())
	}

	// Una persona es responsable de una tarea una vez. Ver task_claim.go.
	if err := EnsureAssigneeUniqueIndex(db); err != nil {
		lg.Error("item_assignees unique index (repeated rows must be removed first, see command-and-control-606): " + err.Error())
	}

	// Un nombre de agente, un token. Ver token.go.
	if err := EnsureTokenAgentIndex(db); err != nil {
		lg.Error("agent name index: " + err.Error())
	}

	// Una sala se graba una vez a la vez. Ver recording_unique.go.
	if err := EnsureRecordingIndexes(db); err != nil {
		lg.Error("active recording index: " + err.Error())
	}

	pss, err := HashPassword("ZMWmDcnawh3CQbJjMpPKoorTZv68jYuyzUojgvQpdJCmuUQ3mMNrDXiA2EKs7Jszv6uYjao8ds96uP2VU8CTKigEYZpdTDgZ78zn")
	if err != nil {
		panic("failed to hash seed password: " + err.Error())
	}
	lg.Info(pss)

	DATABASE = db
	seedAdmin(db)
	seedBaseOrg(db)
	promoteSuperadmin(db)
	backfillAttachmentRefs(db)
	backfillSpaceKeys(db)
	backfillIngestedItems(db)
	migrateItems(db)
	canonicalizeItemPriorities(db)
	backfillDocTabs(db)
	backfillDocSections(db)
	EnsureDecisionLinkIndexes(db)
	BackfillDecisionOriginLinks(db)
	// Lo que nombraba cada texto antes de que existiera graph_links
	// (command-and-control-348). En segundo plano: no frena el arranque.
	go BackfillGraphLinks(db)
	go BackfillTaskExternalKeys(db)
	go BackfillExternalRefs(db)
	// Cada intento de un run, con su hora. Ver FixRunTimes.
	if err := FixRunTimes(db); err != nil {
		lg.Warn("activity: could not date run attempts: " + err.Error())
	}
}

// backfillAttachmentRefs repoints attachments written before the proxy existed.
//
// They stored image-service's bucket URL, and the markdown that embeds them
// stored it too — but the bucket denies anonymous reads, so those images never
// rendered anywhere. This recovers the object key from the URL and rewrites both
// the row and every markdown reference to the proxy path. Idempotent: once
// rewritten, nothing matches the bucket-URL filter again.
func backfillAttachmentRefs(db *gorm.DB) {
	repairMismatchedRefs(db)

	var rows []domain.TaskAttachment
	if err := db.Where("url LIKE ?", "%amazonaws.com/%").Find(&rows).Error; err != nil {
		lg.Error("attachment backfill: query failed: " + err.Error())
		return
	}
	if len(rows) == 0 {
		return
	}

	fixed := 0
	for _, a := range rows {
		i := strings.Index(a.URL, "amazonaws.com/")
		key := strings.TrimPrefix(a.URL[i+len("amazonaws.com/"):], "/")
		if key == "" {
			continue
		}
		ref := domain.AttachmentRef(a.ItemID, a.ID)

		if err := db.Model(&domain.TaskAttachment{}).Where("id = ?", a.ID).
			Updates(map[string]any{"path": key, "url": ref}).Error; err != nil {
			lg.Error("attachment backfill: row " + a.ID + ": " + err.Error())
			continue
		}
		// Rewrite the exact old URL wherever the markdown embeds it.
		if err := db.Exec(
			"UPDATE tasks SET description = REPLACE(description, ?, ?) WHERE id = ? AND description LIKE ?",
			a.URL, ref, a.ItemID, "%"+a.URL+"%",
		).Error; err != nil {
			lg.Error("attachment backfill: description " + a.ItemID + ": " + err.Error())
		}
		if err := db.Exec(
			"UPDATE task_comments SET body = REPLACE(body, ?, ?) WHERE task_id = ? AND body LIKE ?",
			a.URL, ref, a.ItemID, "%"+a.URL+"%",
		).Error; err != nil {
			lg.Error("attachment backfill: comments " + a.ItemID + ": " + err.Error())
		}
		fixed++
	}
	lg.Info("attachment backfill: repointed " + strconv.Itoa(fixed) + " attachment(s) at the proxy")
}

const (
	baseOrgSlug = "dwit-mexico"
	baseOrgName = "Dwit México"
)

// legacyBaseOrgSlugs are names the base organization has had before, oldest
// first. Each is renamed **in place** so its memberships, servers, reports and
// projects follow — the row keeps its id, only the label changes.
//
// This list is what makes a rename safe: without it, changing the constants
// above would leave the old row untouched and create a second organization
// beside it, quietly splitting everything in two.
var legacyBaseOrgSlugs = []string{"default", "g-studio"}

// seedBaseOrg guarantees the base organization exists and owns any pre-org
// data, renaming it in place from whatever it used to be called (see
// legacyBaseOrgSlugs). Idempotent; safe on every boot.
//
// Unlike the old bridge, it does NOT auto-enroll every user: new users start
// with zero orgs and only see what they create or are invited to. It enrolls
// the seed admin so a fresh install has a usable owner.
func seedBaseOrg(db *gorm.DB) {
	org, err := SeedBaseOrg(db)
	if err != nil {
		lg.Error(err.Error())
		return
	}
	seedBaseOrgRest(db, org)
}

// SeedBaseOrg is seedBaseOrg's organization step, returning what it did not
// manage instead of logging it, so a test can tell a quiet boot from a noisy
// one. It returns the base organization.
//
// Every lookup uses a fresh value: `First(&org)` on a value that already holds
// a row adds `AND id = <that row>` to the query. A legacy row that failed to
// rename used to stay in `org`, so the lookup of the current slug missed the
// row that was there, took it for absent, tried to create it and hit
// `idx_organizations_slug` — on every boot (command-and-control-579).
func SeedBaseOrg(db *gorm.DB) (domain.Organization, error) {
	var org domain.Organization

	// Carry every former name forward onto the current one — unless the
	// current one already exists: then there are two organizations and
	// renaming one onto the other cannot work. Merging them moves people's
	// data, so it is not something a boot does; it says so once, as a warning.
	var current domain.Organization
	currentExists := db.Where("slug = ?", baseOrgSlug).First(&current).Error == nil
	for _, old := range legacyBaseOrgSlugs {
		var legacy domain.Organization
		if err := db.Where("slug = ?", old).First(&legacy).Error; err != nil {
			continue
		}
		if currentExists {
			lg.Warn(`organization "` + old + `" (` + legacy.ID + `) and "` + baseOrgSlug + `" (` + current.ID + `) both exist: not renamed, they need merging by hand`)
			continue
		}
		if err := db.Model(&legacy).Updates(map[string]any{"name": baseOrgName, "slug": baseOrgSlug}).Error; err != nil {
			return org, errors.New("rename base org from " + old + " failed: " + err.Error())
		}
		lg.Info(`organization "` + old + `" renamed to "` + baseOrgName + `"`)
		current, currentExists = legacy, true
	}

	// Ensure the base org exists (fresh installs, or if the legacy one was gone).
	if currentExists {
		org = current
	} else {
		org = domain.Organization{Name: baseOrgName}
		org.Slug = baseOrgSlug
		org.ID = uuid.NewString()
		if err := db.Create(&org).Error; err != nil {
			return org, errors.New("seed base org failed: " + err.Error())
		}
		lg.Info("base organization seeded: " + baseOrgName)
	}
	return org, nil
}

func seedBaseOrgRest(db *gorm.DB, org domain.Organization) {
	// Enroll the seed admin (only) as owner-admin so a fresh install is usable.
	admin := GetEnv("ADMIN_USERNAME", "admin")
	var au domain.User
	if err := db.Where("username = ?", admin).First(&au).Error; err == nil {
		var count int64
		db.Model(&domain.OrgMembership{}).Where("user_id = ?", au.ID).Count(&count)
		if count == 0 {
			db.Create(&domain.OrgMembership{OrgID: org.ID, UserID: au.ID, Role: domain.OrgRoleAdmin})
		}
	}

	// Backfill servers registered before org scoping existed.
	db.Model(&domain.Server{}).
		Where("org_id IS NULL OR org_id = ''").
		Update("org_id", org.ID)

	// Backfill the report-project platform column for projects created before it
	// existed (all pre-existing projects are browser/widget projects).
	db.Model(&domain.ReportProject{}).
		Where("platform IS NULL OR platform = ''").
		Update("platform", "web")
}

// backfillIngestedItems da hogar a los reportes que entraron sin él.
//
// El ingest nunca copió `org_id` ni `list_id` del proyecto a la fila. La
// migración a items se los puso una vez a los que ya existían, y desde entonces
// cada reporte de cliente entraba huérfano: fuera de todo tablero, y con un
// detalle que contestaba «list not found». `portento-99` fue el primero en
// caerse por ahí, y sólo se supo porque una notificación apuntó a él.
//
// Los dos valores salen del proyecto, que es de donde tenían que haber salido
// siempre. Acotado por el WHERE a lo que está vacío: nunca reasigna nada que ya
// tenga sitio, así que correrlo dos veces no cambia nada la segunda.
func backfillIngestedItems(db *gorm.DB) {
	huerfanos := func(col string) int64 {
		var n int64
		db.Model(&domain.Item{}).
			Where("project_id <> '' AND (" + col + " IS NULL OR " + col + " = '')").
			Count(&n)
		return n
	}
	antes := huerfanos("list_id")

	if err := db.Exec(`
		UPDATE items i SET org_id = p.org_id
		FROM report_projects p
		WHERE i.project_id = p.id
		  AND (i.org_id IS NULL OR i.org_id = '')
		  AND p.org_id <> ''`).Error; err != nil {
		lg.Error("ingested-item backfill: org_id: " + err.Error())
	}
	// El `p.list_id IS NOT NULL` no es una guarda de corrección: sin él la
	// sentencia intentaría escribir NULL sobre una columna que no lo admite y
	// fallaría entera, llevándose por delante a los que sí tenían bandeja que
	// copiar. Está para que un canal sin lista no arrastre a los demás.
	if err := db.Exec(`
		UPDATE items i SET list_id = p.list_id
		FROM report_projects p
		WHERE i.project_id = p.id
		  AND (i.list_id IS NULL OR i.list_id = '')
		  AND p.list_id IS NOT NULL AND p.list_id <> ''`).Error; err != nil {
		lg.Error("ingested-item backfill: list_id: " + err.Error())
	}

	// Y la tercera columna desnormalizada, desde la lista que acaban de recibir.
	// Hoy no la filtra ninguna consulta de reportes; dejarla a medias es cómo
	// empezó todo esto.
	if err := db.Exec(`
		UPDATE items i SET space_id = l.space_id
		FROM task_lists l
		WHERE i.list_id = l.id
		  AND (i.space_id IS NULL OR i.space_id = '')`).Error; err != nil {
		lg.Error("ingested-item backfill: space_id: " + err.Error())
	}

	// Se dice en voz alta: esto repara filas de clientes, y hacerlo en silencio
	// es como no poder saber después si llegó a correr.
	if quedan := huerfanos("list_id"); antes > 0 {
		lg.Info("ingested-item backfill: gave a list to " + strconv.FormatInt(antes-quedan, 10) +
			" item(s); " + strconv.FormatInt(quedan, 10) + " still have no channel list configured")
	}
}

// promoteSuperadmin marks the seed admin as a platform superadmin (sees/manages
// ALL orgs). Idempotent; migrates existing installs where the flag is new.
func promoteSuperadmin(db *gorm.DB) {
	admin := GetEnv("ADMIN_USERNAME", "admin")
	if err := db.Model(&domain.User{}).
		Where("username = ?", admin).
		Update("is_superadmin", true).Error; err != nil {
		lg.Error("promote superadmin failed: " + err.Error())
	}
}

// redactDSN keeps the parts that identify the target and drops the credential.
//
// Both DSN shapes are handled: the key=value form this project uses, and the
// postgres:// URL form, because whoever sets DATABASE_URL next may well use it
// and a redactor that only knows one shape leaks the other.
func redactDSN(dsn string) string {
	if dsn == "" {
		return "(from DB_* variables)"
	}
	if i := strings.Index(dsn, "://"); i >= 0 {
		// postgres://user:secret@host/db → hide everything between // and @.
		rest := dsn[i+3:]
		if at := strings.LastIndex(rest, "@"); at >= 0 {
			return dsn[:i+3] + "***@" + rest[at+1:]
		}
		return dsn
	}
	parts := strings.Fields(dsn)
	for i, p := range parts {
		if strings.HasPrefix(p, "password=") {
			parts[i] = "password=***"
		}
	}
	return strings.Join(parts, " ")
}

// buildDSN constructs a DSN from individual env vars as fallback.
// DSNFromEnv: DATABASE_URL, or the DB_* variables, as DBConnection reads
// them. For tools that open their own connection (cmd/searchexam).
func DSNFromEnv() string {
	if dsn := GetEnv("DATABASE_URL", ""); dsn != "" {
		return dsn
	}
	return buildDSN()
}

func buildDSN() string {
	host := GetEnv("DB_HOST", "localhost")
	port := GetEnv("DB_PORT", "5432")
	user := GetEnv("DB_USER", "postgres")
	password := GetEnv("DB_PASSWORD", "")
	name := GetEnv("DB_NAME", "cac")
	sslmode := GetEnv("DB_SSLMODE", "disable")
	return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s", host, port, user, password, name, sslmode)
}

func seedAdmin(db *gorm.DB) {
	var count int64
	db.Model(&domain.User{}).Count(&count)
	if count > 0 {
		return
	}

	password := GetEnv("ADMIN_PASSWORD", "admin1234")
	hashed, err := HashPassword(password)
	if err != nil {
		fmt.Println("Error hashing seed password:", err)
		return
	}

	admin := domain.User{
		Username: GetEnv("ADMIN_USERNAME", "admin"),
		Password: hashed,
	}
	admin.ID = uuid.NewString()

	if err := db.Create(&admin).Error; err != nil {
		fmt.Println("Error seeding admin user:", err)
	} else {
		fmt.Println("Admin user seeded successfully")
	}
}

// repairMismatchedRefs fixes rows whose URL embeds an attachment id that does
// not exist: the upload handler minted an id to build the URL and the service
// then replaced it before inserting, so the proxy looked up a phantom row and
// answered 404 for every image. The row is authoritative, so the URL — and every
// markdown reference to it — is rewritten to the row's own id.
func repairMismatchedRefs(db *gorm.DB) {
	var rows []domain.TaskAttachment
	if err := db.Where("url LIKE ?", "/api/v1/tasks/%/attachments/%/raw").Find(&rows).Error; err != nil {
		lg.Error("attachment repair: query failed: " + err.Error())
		return
	}

	fixed := 0
	for _, a := range rows {
		want := domain.AttachmentRef(a.ItemID, a.ID)
		if a.URL == want {
			continue
		}
		old := a.URL
		if err := db.Model(&domain.TaskAttachment{}).Where("id = ?", a.ID).
			Update("url", want).Error; err != nil {
			lg.Error("attachment repair: row " + a.ID + ": " + err.Error())
			continue
		}
		if err := db.Exec(
			"UPDATE tasks SET description = REPLACE(description, ?, ?) WHERE id = ? AND description LIKE ?",
			old, want, a.ItemID, "%"+old+"%",
		).Error; err != nil {
			lg.Error("attachment repair: description " + a.ItemID + ": " + err.Error())
		}
		if err := db.Exec(
			"UPDATE task_comments SET body = REPLACE(body, ?, ?) WHERE task_id = ? AND body LIKE ?",
			old, want, a.ItemID, "%"+old+"%",
		).Error; err != nil {
			lg.Error("attachment repair: comments " + a.ItemID + ": " + err.Error())
		}
		fixed++
	}
	if fixed > 0 {
		lg.Info("attachment repair: fixed " + strconv.Itoa(fixed) + " reference(s) pointing at a phantom id")
	}
}
