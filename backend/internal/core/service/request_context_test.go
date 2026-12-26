package service

import (
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func TestAnOpenRequestCarriesWhereItsTaskStands(t *testing.T) {
	f := newRequestFixture(t)
	f.db.Exec("UPDATE items SET handoff = ? WHERE id = 'it-0'",
		"**Done:** the panel is in.\n\nSecond paragraph.")
	v := f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestDecide,
		`{"question":"q","options":[{"label":"a","consequence":"x"},{"label":"b","consequence":"y"}]}`)
	got := f.svc.View(f.find(t, v.Code), "u-ana", false)
	if got.TaskContext == nil || got.TaskContext.Where != "Done: the panel is in." {
		t.Fatalf("where it stands: %+v", got.TaskContext)
	}
	if got.Stage != domain.RequestStageStart || got.Deliverable == nil || got.Deliverable.ID != "it-0" {
		t.Fatalf("a decision with nothing built is start-up: %q %+v", got.Stage, got.Deliverable)
	}

	f.db.Exec("UPDATE items SET handoff = 'See https://github.com/acme/app/pull/7 for it' WHERE id = 'it-0'")
	got = f.svc.View(f.find(t, v.Code), "u-ana", false)
	if got.Stage != domain.RequestStageRest || len(got.TaskContext.PRs) != 1 || got.TaskContext.PRs[0].Title != "app#7" {
		t.Fatalf("a cited PR means building started: %q %+v", got.Stage, got.TaskContext.PRs)
	}
	if !strings.HasSuffix(got.TaskContext.PRs[0].URL, "/pull/7") {
		t.Fatal(got.TaskContext.PRs[0].URL)
	}
}

func TestOnlyDecisionsAndInputsAreStartUp(t *testing.T) {
	f := newRequestFixture(t)
	run := f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestRun,
		`{"command":"ls","where":"w","expected":"e"}`)
	if got := f.svc.View(f.find(t, run.Code), "u-ana", false); got.Stage != domain.RequestStageRest {
		t.Fatalf("a command to run is not start-up: %q", got.Stage)
	}
	need := f.create(t, "it-1", "u-ana", "ana", domain.ViaMCP, domain.RequestObtain, `{"what":"w","from":"x"}`)
	f.db.Exec("UPDATE items SET parent_id = 'it-1', status = ? WHERE id = 'it-2'", domain.ReportResolved)
	got := f.svc.View(f.find(t, need.Code), "u-ana", false)
	if got.Stage != domain.RequestStageRest {
		t.Fatalf("a finished subtask means the deliverable is under way: %q", got.Stage)
	}
	out, err := f.svc.Withdraw(f.find(t, need.Code), "u-ana")
	if err != nil || out.TaskContext != nil || out.Stage != "" {
		t.Fatalf("a closed request carries none of it: %v %+v", err, out)
	}
}
