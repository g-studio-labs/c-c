package http

import (
	"fmt"
	"strings"
	"sync"
	"sync/atomic"
	"testing"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// mergedPR: el `closed` de una PR fusionada, con quién la fusionó (o sin
// `merged_by`, como la trae el listado del relleno).
func mergedPR(number int, head, mergedBy, updated string) string {
	by := "null"
	if mergedBy != "" {
		by = fmt.Sprintf(`{"login":%q}`, mergedBy)
	}
	return fmt.Sprintf(`{"action":"closed","number":%d,"repository":{"id":100,"full_name":"dwit/api"},
		"pull_request":{"title":"pieza","body":"","html_url":"https://github.com/dwit/api/pull/%d",
		"state":"closed","draft":false,"merged":true,"created_at":"2026-10-08T09:00:00Z","updated_at":%q,
		"user":{"login":"bot"},"merged_by":%s,"head":{"ref":%q,"sha":"abc1234def5678abc1234def5678abc1234def56"},
		"base":{"ref":"main"}}}`, number, number, updated, by, head)
}

// Quién fusionó una PR se guarda del webhook, y si es la misma persona que
// reclamó la pieza, la pieza se marca y su dueño tiene un pedido en «Por
// atender»; una vez, aunque GitHub lo entregue dos veces. No se bloquea nada:
// GitHub ya fusionó (command-and-control-606, fase 3).
//
// Roturas que atrapa: no leer `merged_by`; que el relleno (que no lo trae)
// borre el que dejó el webhook; comparar el login sin pasarlo a minúsculas;
// marcar cuando fusionó otra persona, o una tarea que no es pieza; acusar con
// un login que tienen dos; avisar dos veces; avisarle a otro que al dueño; y
// escribirle en otro idioma que el suyo.
//
// Mutante equivalente: quitar `item.GoalID == nil` en launcherMerged no lo
// atrapa nada, porque MarkMergedByLauncher vuelve a exigir `goal_id IS NOT
// NULL` en el UPDATE; la de Go sólo se ahorra la consulta del login.
func TestMergedByIsRecordedFromTheWebhook(t *testing.T) {
	f, cleanup := githubSetup(t)
	defer cleanup()
	db := f.db
	if err := db.AutoMigrate(&domain.User{}, &domain.OrgMembership{}, &domain.Goal{}, &domain.Request{}); err != nil {
		t.Fatal(err)
	}
	auth := service.NewAuthService(repository.NewAuthRepository(db))
	for _, u := range []struct{ id, login string }{{"u-ana", "@Ana-GH"}, {"u-bea", "bea-gh"}, {"u-cid", "cid-gh"}} {
		user := &domain.User{Username: u.id}
		user.ID = u.id
		if err := db.Create(user).Error; err != nil {
			t.Fatal(err)
		}
		if err := db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: u.id, Role: domain.OrgRoleMember}).Error; err != nil {
			t.Fatal(err)
		}
		login := u.login
		if err := auth.UpdateProfile(u.id, domain.UpdateProfileRequest{GitHubLogin: &login}); err != nil {
			t.Fatal(err)
		}
	}
	// La dueña lee cac en castellano; quien fusiona, en lo que sea.
	db.Model(&domain.User{}).Where("id = ?", "u-bea").Update("locale", "es")
	goal := &domain.Goal{OrgID: "org-1", SpaceID: "sp-1", Seq: 1, Title: "Meta", OwnerUserID: "u-bea", Status: domain.GoalActive}
	goal.ID = "g-1"
	if err := db.Create(goal).Error; err != nil {
		t.Fatal(err)
	}
	piece := func(id string, seq int, claimer string) {
		it := &domain.Item{OrgID: "org-1", SpaceID: "sp-1", ListID: "l-1", Seq: seq, Title: id, LastClaimUserID: &claimer}
		it.ID = id
		if id != "loose" {
			it.GoalID = &goal.ID
		}
		if err := db.Create(it).Error; err != nil {
			t.Fatal(err)
		}
	}
	piece("by-launcher", 21, "u-ana")
	piece("by-other", 22, "u-ana")
	piece("loose", 23, "u-ana")
	piece("ambiguous", 24, "u-bea")

	svc := service.NewGitHubService(repository.NewGitHubRepository(db),
		service.GitHubConfig{AppSlug: "cac-test", WebhookSecret: ghSecret}, events.NewHub()).
		WithRequests(service.NewRequestService(repository.NewRequestRepository(db), repository.NewTaskRepository(db),
			repository.NewDocRepository(db), nil, nil))
	r := chi.NewRouter()
	InitGitHubRoutesWith(r, svc)
	f.r = r

	f.hook(t, "pull_request", "d-1", mergedPR(21, "cac-21-pieza", "ANA-gh", "2026-10-08T10:00:00Z"))
	f.hook(t, "pull_request", "d-1b", mergedPR(21, "cac-21-pieza", "ANA-gh", "2026-10-08T10:00:00Z"))
	f.hook(t, "pull_request", "d-2", mergedPR(22, "cac-22-pieza", "bea-gh", "2026-10-08T10:00:00Z"))
	f.hook(t, "pull_request", "d-3", mergedPR(23, "cac-23-pieza", "ana-gh", "2026-10-08T10:00:00Z"))
	// Dos personas dicen ser cid-gh: no se acusa a ninguna.
	db.Model(&domain.User{}).Where("id = ?", "u-bea").Update("github_login", "cid-gh")
	f.hook(t, "pull_request", "d-4", mergedPR(24, "cac-24-pieza", "cid-gh", "2026-10-08T10:00:00Z"))
	// El relleno no trae `merged_by`, y llega después.
	f.hook(t, "pull_request", "d-5", mergedPR(21, "cac-21-pieza", "", "2026-10-08T11:00:00Z"))

	if l := f.links("by-launcher", domain.GitLinkPR); len(l) != 1 || l[0].MergedByLogin != "ANA-gh" {
		t.Fatalf("quién la fusionó, y el relleno no lo borra: %+v", l)
	}
	if l := f.links("by-other", domain.GitLinkPR); len(l) != 1 || l[0].MergedByLogin != "bea-gh" {
		t.Fatalf("quién fusionó la otra: %+v", l)
	}
	marked := map[string]bool{}
	var items []domain.Item
	db.Where("id IN ?", []string{"by-launcher", "by-other", "loose", "ambiguous"}).Find(&items)
	for _, it := range items {
		marked[it.ID] = it.MergedByLauncher
	}
	if want := map[string]bool{"by-launcher": true, "by-other": false, "loose": false, "ambiguous": false}; fmt.Sprint(marked) != fmt.Sprint(want) {
		t.Fatalf("marcadas: %v, quería %v", marked, want)
	}
	var requests []domain.Request
	db.Find(&requests)
	if len(requests) != 1 {
		t.Fatalf("un pedido, una vez: %d", len(requests))
	}
	q := requests[0]
	if q.TaskID != "by-launcher" || q.RequestedOfID != "u-bea" || q.RequestedByID != "u-ana" ||
		q.Kind != domain.RequestDecide || q.Status != domain.RequestOpen {
		t.Fatalf("el pedido es al dueño de la meta, sobre la pieza: %+v", q)
	}
	if q.Summary != "La PR #21 la fusionó quien lanzó al agente: https://github.com/dwit/api/pull/21" ||
		!strings.Contains(string(q.Body), "la fusionó @ANA-gh, la misma persona que lanzó al agente") ||
		!strings.Contains(string(q.Body), "Que la revise otra persona") {
		t.Fatalf("el pedido va en el idioma de la dueña: %q %s", q.Summary, q.Body)
	}
}

// Una PR de meta que nombra tres piezas reclamadas por la misma persona deja
// las tres marcadas y UN solo pedido al dueño, que las nombra; entregarla de
// nuevo no abre otro (command-and-control-621, fase 6).
//
// Rotura que atrapa: volver a un pedido por pieza (tres pedidos).
func TestAGoalPRMergedByTheLauncherAsksTheOwnerOnce(t *testing.T) {
	f, cleanup := githubSetup(t)
	defer cleanup()
	db := f.db
	if err := db.AutoMigrate(&domain.User{}, &domain.OrgMembership{}, &domain.Goal{}, &domain.Request{}); err != nil {
		t.Fatal(err)
	}
	auth := service.NewAuthService(repository.NewAuthRepository(db))
	for _, u := range []struct{ id, login string }{{"u-ana", "ana-gh"}, {"u-bea", "bea-gh"}} {
		user := &domain.User{Username: u.id}
		user.ID = u.id
		if err := db.Create(user).Error; err != nil {
			t.Fatal(err)
		}
		if err := db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: u.id, Role: domain.OrgRoleMember}).Error; err != nil {
			t.Fatal(err)
		}
		login := u.login
		if err := auth.UpdateProfile(u.id, domain.UpdateProfileRequest{GitHubLogin: &login}); err != nil {
			t.Fatal(err)
		}
	}
	goal := &domain.Goal{OrgID: "org-1", SpaceID: "sp-1", Seq: 1, Title: "Meta", OwnerUserID: "u-bea", Status: domain.GoalActive}
	goal.ID = "g-1"
	if err := db.Create(goal).Error; err != nil {
		t.Fatal(err)
	}
	for i, title := range []string{"Uno", "Dos", "Tres"} {
		claimer := "u-ana"
		it := &domain.Item{OrgID: "org-1", SpaceID: "sp-1", ListID: "l-1", Seq: 31 + i, Title: title, LastClaimUserID: &claimer, GoalID: &goal.ID}
		it.ID = fmt.Sprintf("p-%d", i)
		if err := db.Create(it).Error; err != nil {
			t.Fatal(err)
		}
	}
	svc := service.NewGitHubService(repository.NewGitHubRepository(db),
		service.GitHubConfig{AppSlug: "cac-test", WebhookSecret: ghSecret}, events.NewHub()).
		WithRequests(service.NewRequestService(repository.NewRequestRepository(db), repository.NewTaskRepository(db),
			repository.NewDocRepository(db), nil, nil))
	r := chi.NewRouter()
	InitGitHubRoutesWith(r, svc)
	f.r = r

	hook := strings.Replace(mergedPR(40, "cac-g1-integration", "ana-gh", "2026-10-08T10:00:00Z"),
		`"title":"pieza"`, `"title":"Meta: cac#31 cac#32 cac#33"`, 1)
	f.hook(t, "pull_request", "d-1", hook)
	f.hook(t, "pull_request", "d-1b", hook)

	var items []domain.Item
	db.Where("goal_id = ?", "g-1").Find(&items)
	for _, it := range items {
		if !it.MergedByLauncher {
			t.Fatalf("la pieza %s debía quedar marcada", it.Title)
		}
	}
	var requests []domain.Request
	db.Find(&requests)
	if len(requests) != 1 {
		t.Fatalf("un pedido por PR, no uno por pieza: %d", len(requests))
	}
	for _, title := range []string{"Uno", "Dos", "Tres"} {
		if !strings.Contains(string(requests[0].Body), title) {
			t.Fatalf("el pedido nombra las tres piezas, falta %s: %s", title, requests[0].Body)
		}
	}
}

// goalMergeFixture: una meta activa con tres piezas de Ana y la pieza «Integrar»
// (la 34), con Bea de dueña y de revisora.
func goalMergeFixture(t *testing.T) (*ghFixture, *repository.GitHubRepository, func()) {
	t.Helper()
	f, cleanup := githubSetup(t)
	db := f.db
	if err := db.AutoMigrate(&domain.User{}, &domain.OrgMembership{}, &domain.Goal{}, &domain.Request{}, &domain.ItemBlock{}); err != nil {
		t.Fatal(err)
	}
	auth := service.NewAuthService(repository.NewAuthRepository(db))
	for _, u := range []struct{ id, login string }{{"u-ana", "ana-gh"}, {"u-bea", "bea-gh"}} {
		user := &domain.User{Username: u.id}
		user.ID = u.id
		if err := db.Create(user).Error; err != nil {
			t.Fatal(err)
		}
		if err := db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: u.id, Role: domain.OrgRoleMember}).Error; err != nil {
			t.Fatal(err)
		}
		login := u.login
		if err := auth.UpdateProfile(u.id, domain.UpdateProfileRequest{GitHubLogin: &login}); err != nil {
			t.Fatal(err)
		}
	}
	goal := &domain.Goal{OrgID: "org-1", SpaceID: "sp-1", Seq: 1, Title: "Meta", OwnerUserID: "u-bea", Status: domain.GoalActive,
		BudgetUSD: 10, WipPerReviewer: 1}
	goal.ID = "g-1"
	if err := db.Create(goal).Error; err != nil {
		t.Fatal(err)
	}
	for i, title := range []string{"Uno", "Dos", "Tres", "Integrar"} {
		claimer, reviewer := "u-ana", "u-bea"
		it := &domain.Item{OrgID: "org-1", SpaceID: "sp-1", ListID: "l-1", Seq: 31 + i, Title: title,
			LastClaimUserID: &claimer, GoalID: &goal.ID, ReviewerUserID: &reviewer, Status: domain.ReportInProgress}
		it.ID = fmt.Sprintf("p-%d", i)
		if err := db.Create(it).Error; err != nil {
			t.Fatal(err)
		}
	}
	gh := repository.NewGitHubRepository(db)
	svc := service.NewGitHubService(gh, service.GitHubConfig{AppSlug: "cac-test", WebhookSecret: ghSecret}, events.NewHub()).
		WithRequests(service.NewRequestService(repository.NewRequestRepository(db), repository.NewTaskRepository(db),
			repository.NewDocRepository(db), nil, nil))
	r := chi.NewRouter()
	InitGitHubRoutesWith(r, svc)
	f.r = r
	return f, gh, cleanup
}

func prWithRef(number int, title, state string) string {
	return strings.Replace(mergedPR(number, "cac-g1-integration", "ana-gh", "2026-10-08T10:00:00Z"),
		`"title":"pieza"`, fmt.Sprintf(`"title":%q`, title), 1)
}

// El PR de «Integrar» lleva sólo la ref de «Integrar» (la de la meta no la ve
// ningún extractor y las de todas pasarían de `MaxTaskRefs`): se enlaza a esa
// pieza, la marca y le deja un pedido al dueño; y mientras está abierto cuenta
// en el tope del revisor.
//
// Roturas que atrapa: no enlazar el PR por la ref de la pieza; no marcar la
// pieza de integración; no contarla en el tope del revisor.
func TestTheIntegrationPiecesPROnlyNeedsItsOwnRef(t *testing.T) {
	f, _, cleanup := goalMergeFixture(t)
	defer cleanup()
	// Con las otras tres terminadas y «Integrar» resuelta, lo único que
	// queda en vuelo es su PR: sin ella el tope daría cero.
	if err := f.db.Exec(`UPDATE items SET status = ? WHERE id IN ('p-0', 'p-1', 'p-2', 'p-3')`, domain.ReportResolved).Error; err != nil {
		t.Fatal(err)
	}
	open := strings.Replace(prWithRef(41, "Integrar: cac#34", ""), `"state":"closed"`, `"state":"open"`, 1)
	open = strings.Replace(open, `"merged":true`, `"merged":false`, 1)
	f.hook(t, "pull_request", "o-1", strings.Replace(open, `"action":"closed"`, `"action":"opened"`, 1))
	f.db.Create(&domain.Item{OrgID: "org-1", SpaceID: "sp-1", ListID: "l-1", Seq: 99, Title: "libre", Status: domain.ReportPending,
		Autonomy: domain.AutonomyAuto, GoalID: ptr("g-1"), ReviewerUserID: ptr("u-bea"), Rank: "0.5"})
	loads, err := repository.NewGoalRepository(f.db, repository.NewTaskRepository(f.db)).ReviewerLoads(repository.ClaimScope{GoalID: "g-1"})
	if err != nil || len(loads) != 1 || loads[0].UserID != "u-bea" || loads[0].Open != 1 {
		t.Fatalf("su PR abierta cuenta una vez en el tope del revisor: %v %+v", err, loads)
	}
	f.hook(t, "pull_request", "m-1", prWithRef(41, "Integrar: cac#34", ""))
	loads, err = repository.NewGoalRepository(f.db, repository.NewTaskRepository(f.db)).ReviewerLoads(repository.ClaimScope{GoalID: "g-1"})
	if err != nil || len(loads) != 0 {
		t.Fatalf("fusionada, su PR deja de contar y el revisor ya no está al tope: %v %+v", err, loads)
	}
	var it domain.Item
	f.db.First(&it, "id = ?", "p-3")
	if !it.MergedByLauncher {
		t.Fatal("la pieza de integración queda marcada")
	}
	var requests []domain.Request
	f.db.Find(&requests)
	if len(requests) != 1 || requests[0].TaskID != "p-3" {
		t.Fatalf("un pedido, sobre la pieza de integración: %+v", requests)
	}
	for _, id := range []string{"p-0", "p-1", "p-2"} {
		var other domain.Item
		f.db.First(&other, "id = ?", id)
		if other.MergedByLauncher {
			t.Fatalf("%s no la nombraba el PR", id)
		}
	}
}

func ptr(s string) *string { return &s }

// La misma PR fusionada entregada a la vez por dos réplicas deja un pedido,
// no dos: una `Gate` retiene a la primera justo antes de marcar y la segunda
// corre entera.
//
// Roturas que atrapa: pedir con las candidatas en vez de con lo que el UPDATE
// devolvió; marcar pieza a pieza con el pedido tras cada una.
func TestTwoDeliveriesOfAMergedGoalPRAskOnce(t *testing.T) {
	f, gh, cleanup := goalMergeFixture(t)
	defer cleanup()
	arrived, gate := make(chan struct{}), make(chan struct{})
	var held atomic.Bool
	gh.SetMarkHook(func() {
		if held.CompareAndSwap(false, true) {
			close(arrived)
			<-gate
		}
	})
	defer gh.SetMarkHook(nil)
	body := prWithRef(42, "Meta: cac#31 cac#32 cac#33", "")
	var wg sync.WaitGroup
	codes := make(chan int, 2)
	wg.Add(1)
	go func() { defer wg.Done(); codes <- f.send("pull_request", "r-1", body, sign(body)) }()
	<-arrived
	codes <- f.send("pull_request", "r-2", body, sign(body))
	close(gate)
	wg.Wait()
	close(codes)
	for c := range codes {
		if c != 204 {
			t.Fatalf("webhook → %d", c)
		}
	}
	var requests []domain.Request
	f.db.Find(&requests)
	if len(requests) != 1 {
		t.Fatalf("dos entregas a la vez, un pedido: %d", len(requests))
	}
}

// Marcar las piezas es todo o nada: si una no se puede marcar, ninguna queda
// marcada, y el pedido no sale a medias. Una restricción en la base de pruebas
// hace fallar sólo a `p-2`.
//
// Roturas que atrapa: una sentencia por pieza (p-0 y p-1 se quedarían marcadas
// al fallar p-2).
func TestMarkingAMergedGoalsPiecesIsAllOrNothing(t *testing.T) {
	f, gh, cleanup := goalMergeFixture(t)
	defer cleanup()
	if err := f.db.Exec(`ALTER TABLE items ADD CONSTRAINT only_p2_unmarked CHECK (NOT (id = 'p-2' AND merged_by_launcher))`).Error; err != nil {
		t.Fatal(err)
	}
	defer f.db.Exec(`ALTER TABLE items DROP CONSTRAINT IF EXISTS only_p2_unmarked`)
	marked, err := gh.MarkMergedByLauncher([]string{"p-0", "p-1", "p-2"})
	if err == nil {
		t.Fatalf("p-2 no se puede marcar y la llamada debía fallar: %v", marked)
	}
	var left int64
	f.db.Model(&domain.Item{}).Where("merged_by_launcher").Count(&left)
	if left != 0 {
		t.Fatalf("fallar a medias dejó %d piezas marcadas", left)
	}
}
