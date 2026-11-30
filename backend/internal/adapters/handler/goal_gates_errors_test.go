package handler

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Las puertas de una meta contestan con su código y su frase
// (command-and-control-606, fase 3): un agente imprime lo que le llega, y con
// «409» a secas no sabe si espera, avisa o se va.
//
// Roturas que atrapa: que una de las dos puertas deje caer el veredicto al
// 500 o lo diga con otro código; que claim-next conteste `nothing-ready` (o
// 500) por el presupuesto o el tope, o sin su cuenta; y que un veredicto mal
// dicho, o un descarte sin motivo, no sea un 400 con su código.
func TestTheGoalGatesAnswerWithTheirCodes(t *testing.T) {
	answer := func(mapError func(http.ResponseWriter, error) bool, err error) (int, domain.APIResponse[map[string]any]) {
		t.Helper()
		rec := httptest.NewRecorder()
		if !mapError(rec, err) {
			t.Fatalf("%v cayó al default y saldría como 500", err)
		}
		var body domain.APIResponse[map[string]any]
		if e := json.Unmarshal(rec.Body.Bytes(), &body); e != nil {
			t.Fatal(e)
		}
		return rec.Code, body
	}

	refusal := &service.NeedsCleanVerdictError{To: domain.ReportResolved, Facts: domain.PieceVerdict{IsPiece: true}}
	for door, mapError := range map[string]func(http.ResponseWriter, error) bool{
		"board": mapTaskError, "reports": mapReportError, "goals": mapGoalError,
	} {
		code, body := answer(mapError, refusal)
		if code != http.StatusConflict || body.Error != "needs-clean-verdict" || body.Message != refusal.Error() {
			t.Fatalf("%s: %d %q %q", door, code, body.Error, body.Message)
		}
	}

	for door, mapError := range map[string]func(http.ResponseWriter, error) bool{
		"board": mapTaskError, "reports": mapReportError,
	} {
		code, body := answer(mapError, service.ErrReasonRequired)
		if code != http.StatusBadRequest || body.Error != "reason-required" {
			t.Fatalf("%s, sin motivo: %d %q", door, code, body.Error)
		}
	}

	code, body := answer(mapGoalError, &domain.BudgetSpentError{Pieces: 2,
		Goals: []domain.GoalSpend{{GoalID: "g-1", BudgetUSD: 10, SpentUSD: 10}}})
	if code != http.StatusConflict || body.Error != "budget-spent" || body.Data["pieces"] != float64(2) || body.Data["goals"] == nil {
		t.Fatalf("presupuesto: %d %+v", code, body)
	}
	code, body = answer(mapGoalError, &domain.ReviewerAtCapacityError{Pieces: 1,
		Reviewers: []domain.ReviewerLoad{{UserID: "u-bea", Open: 5, Cap: 5}}})
	if code != http.StatusConflict || body.Error != "reviewer-at-capacity" || body.Data["reviewers"] == nil {
		t.Fatalf("tope: %d %+v", code, body)
	}
	code, body = answer(mapGoalError, &service.VerdictInvalidError{Msg: "a verdict says PASA or FALLA"})
	if code != http.StatusBadRequest || body.Error != "verdict-invalid" {
		t.Fatalf("veredicto: %d %+v", code, body)
	}
}
