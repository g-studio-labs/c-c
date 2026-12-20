package repository

import (
	"fmt"
	"testing"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func agentUsageDB(t *testing.T) *gorm.DB {
	t.Helper()
	if GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			GetEnv("DB_HOST", "localhost"), GetEnv("DB_PORT", "5432"),
			GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""),
			name, GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	const name = "cac_test_agent_usage"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	})
	if err := db.AutoMigrate(&domain.AgentCall{}); err != nil {
		t.Fatal(err)
	}
	return db
}

// Lo que se lee para decidir si un hook ayuda o es ruido
// (command-and-control-347): cuántas veces se llamó cada herramienta, y de lo
// que enseñó cada hook, cuánto abrió después la misma persona.
//
// Roturas que atrapa: contar dos veces una llamada que hace varias peticiones
// (mismo callID); mezclar los hooks con las herramientas; contar como abierto
// lo que abrió otra persona, lo abierto antes de enseñarlo o mucho después;
// contar como abierto que otro hook lo enseñara otra vez; no acotar a quien
// pregunta.
func TestUsageCountsCallsOnceAndWhatWasShownThenOpened(t *testing.T) {
	db := agentUsageDB(t)
	r := NewAgentUsageRepository(db)
	at := func(callID string, d time.Duration) {
		if err := db.Model(&domain.AgentCall{}).Where("call_id = ?", callID).Update("created_at", time.Now().Add(d)).Error; err != nil {
			t.Fatal(err)
		}
	}
	for _, c := range [][4]string{
		{"u1", "get_task", "c1", "cc-7"},
		{"u1", "get_task", "c1", "cc-7"}, // la segunda petición de la misma llamada
		{"u1", "get_incident", "c2", "inc-1"},
		{"u2", "get_incident", "c3", "inc-2"}, // otra persona abre lo que se le enseñó a u1
		{"u1", "get_incident", "c4", "inc-3"}, // antes de enseñarlo
		{"u1", "get_incident", "c5", "inc-4"}, // tres horas después
	} {
		if err := r.RecordCall(c[0], c[1], c[2], c[3], domain.AgentCallMeta{}); err != nil {
			t.Fatal(err)
		}
	}
	if err := r.RecordShown("u1", domain.AgentShownRequest{Hook: "cac-prompt",
		Targets: []string{"inc-1", "inc-2", "inc-3", "inc-4", "inc-5"}}); err != nil {
		t.Fatal(err)
	}
	if err := r.RecordShown("u1", domain.AgentShownRequest{Hook: "cac-edit", Targets: []string{"inc-5"}}); err != nil {
		t.Fatal(err)
	}
	// Lo enseñado, hace una hora; lo abierto, alrededor.
	db.Model(&domain.AgentCall{}).Where("tool LIKE 'hook:%'").Update("created_at", time.Now().Add(-time.Hour))
	at("c2", -30*time.Minute)
	at("c3", -30*time.Minute)
	at("c4", -2*time.Hour)
	at("c5", 2*time.Hour)

	all, err := r.Usage(domain.AgentUsageFilter{Since: time.Now().Add(-24 * time.Hour)})
	if err != nil {
		t.Fatal(err)
	}
	calls := map[string]int{}
	for _, x := range all.Tools {
		calls[x.Tool] = x.Calls
	}
	if calls["get_task"] != 1 || calls["get_incident"] != 4 || len(calls) != 2 {
		t.Errorf("herramientas: %+v", all.Tools)
	}
	shown := map[string][2]int{}
	for _, x := range all.Shown {
		shown[x.Hook] = [2]int{x.Shown, x.Opened}
	}
	if shown["cac-prompt"] != [2]int{5, 1} {
		t.Errorf("cac-prompt enseñó 5 y u1 abrió 1 a tiempo: %+v", shown["cac-prompt"])
	}
	if shown["cac-edit"] != [2]int{1, 0} {
		t.Errorf("que otro hook lo enseñe no es abrirlo: %+v", shown["cac-edit"])
	}

	mine, _ := r.Usage(domain.AgentUsageFilter{UserID: "u2", Since: time.Now().Add(-24 * time.Hour)})
	if len(mine.Tools) != 1 || mine.Tools[0].Calls != 1 || len(mine.Shown) != 0 {
		t.Errorf("u2 ve lo de otros: %+v", mine)
	}
}

func TestUsageGroupsAndFiltersBySkillVersionAndHarnessAgent(t *testing.T) {
	db := agentUsageDB(t)
	r := NewAgentUsageRepository(db)

	seed := []struct {
		user, tool, callID, target string
		meta                       domain.AgentCallMeta
	}{
		{"u1", "get_task", "cv1", "cc-1", domain.AgentCallMeta{SkillVersion: "V33", HarnessVersion: "1.2.0", HarnessAgent: "Builder"}},
		{"u1", "update_task", "cv2", "cc-1", domain.AgentCallMeta{SkillVersion: "v33", HarnessVersion: "1.2.0", HarnessAgent: "builder"}},
		{"u2", "get_task", "cv3", "cc-2", domain.AgentCallMeta{SkillVersion: "v33", HarnessVersion: "1.2.0", HarnessAgent: "reviewer"}},
		{"u1", "search", "cv4", "", domain.AgentCallMeta{SkillVersion: "v32", HarnessVersion: "1.1.0", HarnessAgent: "sorter"}},
		{"u3", "get_context", "cv5", "", domain.AgentCallMeta{SkillVersion: "uninstalled"}},
		{"u4", "get_task", "cv6", "cc-3", domain.AgentCallMeta{}}, // empty provenance from older binary
	}
	for _, s := range seed {
		if err := r.RecordCall(s.user, s.tool, s.callID, s.target, s.meta); err != nil {
			t.Fatal(err)
		}
	}
	// Simulate a pre-migration row with NULL provenance columns to confirm COALESCE merges NULL with ''.
	if err := db.Exec(
		`INSERT INTO agent_calls (id, call_id, user_id, tool, target, skill_version, harness_version, harness_agent, created_at)
		 VALUES ('legacy-null', 'cv7', 'u4', 'search', '', NULL, NULL, NULL, NOW())`,
	).Error; err != nil {
		t.Fatal(err)
	}
	// Hook rows must not pollute version/agent call breakdowns.
	if err := r.RecordShown("u1", domain.AgentShownRequest{Hook: "cac-prompt", Targets: []string{"cc-1"}}); err != nil {
		t.Fatal(err)
	}

	since := time.Now().Add(-24 * time.Hour)
	bySkill, err := r.Usage(domain.AgentUsageFilter{Since: since, GroupBy: domain.AgentGroupSkillVersion})
	if err != nil {
		t.Fatal(err)
	}
	if bySkill.GroupBy != domain.AgentGroupSkillVersion {
		t.Fatalf("GroupBy = %q", bySkill.GroupBy)
	}

	skillCounts := map[string][2]int{}
	for _, s := range bySkill.BySkillVersion {
		skillCounts[s.SkillVersion] = [2]int{s.Calls, s.Users}
	}
	if skillCounts["v33"] != [2]int{3, 2} || skillCounts["v32"] != [2]int{1, 1} ||
		skillCounts["uninstalled"] != [2]int{1, 1} || skillCounts[""] != [2]int{2, 1} {
		t.Fatalf("unexpected BySkillVersion: %+v", bySkill.BySkillVersion)
	}

	agentCounts := map[string][2]int{}
	for _, a := range bySkill.ByHarnessAgent {
		agentCounts[a.HarnessAgent] = [2]int{a.Calls, a.Users}
	}
	if agentCounts["builder"] != [2]int{2, 1} || agentCounts["reviewer"] != [2]int{1, 1} ||
		agentCounts["sorter"] != [2]int{1, 1} || agentCounts[""] != [2]int{3, 2} {
		t.Fatalf("unexpected ByHarnessAgent: %+v", bySkill.ByHarnessAgent)
	}

	hvCounts := map[string][2]int{}
	for _, h := range bySkill.ByHarnessVersion {
		hvCounts[h.HarnessVersion] = [2]int{h.Calls, h.Users}
	}
	if hvCounts["1.2.0"] != [2]int{3, 2} || hvCounts["1.1.0"] != [2]int{1, 1} || hvCounts[""] != [2]int{3, 2} {
		t.Fatalf("unexpected ByHarnessVersion: %+v", bySkill.ByHarnessVersion)
	}

	var v33Group *domain.AgentUsageGroup
	for i := range bySkill.Groups {
		if bySkill.Groups[i].Key == "v33" {
			v33Group = &bySkill.Groups[i]
			break
		}
	}
	if v33Group == nil || v33Group.Calls != 3 || v33Group.Users != 2 || len(v33Group.Tools) != 2 {
		t.Fatalf("unexpected v33 group: %+v", v33Group)
	}
	if v33Group.Tools[0].Tool != "get_task" || v33Group.Tools[0].Calls != 2 || v33Group.Tools[1].Tool != "update_task" || v33Group.Tools[1].Calls != 1 {
		t.Fatalf("unexpected v33 tools: %+v", v33Group.Tools)
	}

	byAgent, err := r.Usage(domain.AgentUsageFilter{Since: since, GroupBy: domain.AgentGroupHarnessAgent})
	if err != nil {
		t.Fatal(err)
	}
	if len(byAgent.Groups) != 4 {
		t.Fatalf("expected 4 harness agent groups (builder, reviewer, sorter, empty), got %+v", byAgent.Groups)
	}

	filtered, err := r.Usage(domain.AgentUsageFilter{
		Since:        since,
		SkillVersion: "v33",
		HarnessAgent: "builder",
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(filtered.Tools) != 2 || filtered.Tools[0].Calls != 1 || filtered.Tools[1].Calls != 1 {
		t.Fatalf("filtered tools mismatch: %+v", filtered.Tools)
	}
	if len(filtered.BySkillVersion) != 1 || filtered.BySkillVersion[0].SkillVersion != "v33" || filtered.BySkillVersion[0].Calls != 2 {
		t.Fatalf("filtered BySkillVersion mismatch: %+v", filtered.BySkillVersion)
	}
	if len(filtered.Shown) != 1 || filtered.Shown[0].Hook != "cac-prompt" {
		t.Fatalf("hook shown metrics should stay independent of call filters: %+v", filtered.Shown)
	}
}
