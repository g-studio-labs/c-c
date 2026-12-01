package http

import (
	"fmt"
	"strings"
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
