package http

import (
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Cambiar los nombres de un enlace ya enviado no lo cambia
// (command-and-control-619): mismo id y mismo token, y quien abre después la
// página con el enlace que ya tenía ve la lista nueva. Quitar un nombre que
// ya contestó no se lleva su respuesta. Lo cambian quien lo abrió y un admin;
// otro miembro recibe 403, quien no es de la organización 404, un token sin
// `docs:share` 403, y un enlace revocado o caducado 409.
//
// Roturas que atrapa: dejar que cualquier miembro (o cualquier lector, como
// revocar) cambie la lista; olvidar la ruta en `patWritable` o ponerla con
// otro permiso; reescribir el token o crear un enlace nuevo; borrar las
// respuestas de un nombre quitado; dejar cambiar un enlace cerrado (en el
// servicio o en la escritura, que frena la carrera con revocar); decir «de
// leer» antes que «cerrado»; saltarse los topes de crear.
func TestTheRosterChangesWithoutChangingTheLink(t *testing.T) {
	db := docShareDB(t)
	r := shareRouter(t, db)
	// `cac_pat_<rol>-<quién>_<scope>`, todos de org1 salvo `stranger`.
	middleware.UsePATAuthenticator(func(tok string) (*domain.ClaimsJWT, error) {
		parts := strings.SplitN(strings.TrimPrefix(tok, repository.PATPrefix), "_", 2)
		who := strings.SplitN(parts[0], "-", 2)
		org := "org1"
		if who[1] == "stranger" {
			org = "org2"
		}
		c := &domain.ClaimsJWT{UserID: "u-" + who[1],
			Orgs: []domain.OrgMembershipClaim{{OrgID: org, Role: domain.OrgRole(who[0])}}}
		if len(parts) == 2 && parts[1] != "" {
			c.Scopes = []string{parts[1]}
		}
		return c, nil
	})
	sp := &domain.TaskSpace{OrgID: "org1", Name: "Proteus"}
	db.Create(sp)
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Apps"}
	db.Create(l)
	p, err := repository.NewDocRepository(db).CreatePage("org1", domain.DocOwnerList, l.ID,
		domain.CreateDocPageRequest{Title: "Propuesta", Body: "- [[1 aprobar]] Título nuevo"}, "u-creator")
	if err != nil {
		t.Fatal(err)
	}
	shares := "/api/v1/docs/list/" + l.ID + "/pages/" + p.ID + "/shares"
	create := func(body string) domain.DocShareResponse {
		t.Helper()
		rec := call(r, http.MethodPost, shares, "member-creator_docs:share", body)
		if rec.Code != http.StatusCreated {
			t.Fatalf("creating a link: %d %s", rec.Code, rec.Body)
		}
		var out struct {
			Data domain.DocShareResponse `json:"data"`
		}
		if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
			t.Fatal(err)
		}
		return out.Data
	}
	link := create(`{"ttlHours":168,"mode":"respond","roster":["Ana","Luis"]}`)
	patch := "/api/v1/doc-shares/" + link.ID

	key := strings.Repeat("k", 43)
	answer := fmt.Sprintf(`{"pageId":%q,"point":"1","name":"Ana","verdict":"approve","baseHash":%q}`, p.ID, p.BodyHash)
	if rec := publicCall(r, http.MethodPost, "/api/v1/shared-docs/messages", link.Link, key, answer); rec.Code != http.StatusCreated {
		t.Fatalf("Ana answers: %d %s", rec.Code, rec.Body)
	}

	for _, c := range []struct {
		tok  string
		want int
	}{
		{"member-other_docs:share", http.StatusForbidden},
		{"viewer-creator_docs:share", http.StatusForbidden},
		{"member-creator_docs:write", http.StatusForbidden},
		{"member-creator_docs:manage", http.StatusForbidden},
		{"member-stranger_docs:share", http.StatusNotFound},
	} {
		if rec := call(r, http.MethodPatch, patch, c.tok, `{"roster":["Intruso"]}`); rec.Code != c.want {
			t.Errorf("%s changes the names: %d %s, want %d", c.tok, rec.Code, rec.Body, c.want)
		}
	}

	tooMany := make([]string, domain.MaxRosterNames+1)
	for i := range tooMany {
		tooMany[i] = fmt.Sprintf("Persona %d", i)
	}
	many, _ := json.Marshal(map[string]any{"roster": tooMany})
	for _, body := range []string{
		string(many),
		`{"roster":["` + strings.Repeat("a", domain.MaxRosterNameLen+1) + `"]}`,
		`{"roster":["   "]}`,
	} {
		if rec := call(r, http.MethodPatch, patch, "member-creator_docs:share", body); rec.Code != http.StatusBadRequest {
			t.Errorf("a list over the limits (%.40s…): %d %s", body, rec.Code, rec.Body)
		}
	}
	// Al tope justo sí entra: el límite es el de crear, no uno más estrecho.
	full, _ := json.Marshal(map[string]any{"roster": tooMany[:domain.MaxRosterNames]})
	if rec := call(r, http.MethodPatch, patch, "member-creator_docs:share", string(full)); rec.Code != http.StatusOK {
		t.Errorf("thirty names: %d %s", rec.Code, rec.Body)
	}

	rec := call(r, http.MethodPatch, patch, "member-creator_docs:share", `{"roster":["Luis","Emmanuel","Luis"]}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("the creator changes the names: %d %s", rec.Code, rec.Body)
	}
	var changed struct {
		Data domain.DocShareResponse `json:"data"`
	}
	_ = json.Unmarshal(rec.Body.Bytes(), &changed)
	if changed.Data.ID != link.ID || changed.Data.Link != link.Link {
		t.Errorf("the link changed: %s %s → %s %s", link.ID, link.Link, changed.Data.ID, changed.Data.Link)
	}
	if strings.Join(changed.Data.Roster, ",") != "Luis,Emmanuel" || changed.Data.ResponseCount != 1 {
		t.Errorf("the answer: %+v", changed.Data)
	}

	// Quien abre después con el enlace que ya tenía.
	rec = publicCall(r, http.MethodGet, "/api/v1/shared-docs", link.Link, "", "")
	var pub struct {
		Data domain.PublicSharedDoc `json:"data"`
	}
	if rec.Code != http.StatusOK || json.Unmarshal(rec.Body.Bytes(), &pub) != nil {
		t.Fatalf("the public page with the same link: %d %s", rec.Code, rec.Body)
	}
	if strings.Join(pub.Data.Roster, ",") != "Luis,Emmanuel" {
		t.Errorf("the page offers %v", pub.Data.Roster)
	}
	if len(pub.Data.Messages) != 1 || pub.Data.Messages[0].Name != "Ana" {
		t.Errorf("Ana's answer after taking her off the list: %+v", pub.Data.Messages)
	}
	var kept int64
	db.Model(&domain.DocPointMessage{}).Where("share_id = ? AND name_at_time = ?", link.ID, "Ana").Count(&kept)
	if kept != 1 {
		t.Errorf("Ana's answers in the database: %d", kept)
	}
	var row domain.DocShare
	db.First(&row, "id = ?", link.ID)
	if row.RevokedAt != nil {
		t.Error("changing the names revoked the link")
	}

	// Sin el campo, o con null, no se vacía la lista: 400 y los nombres siguen.
	for _, body := range []string{`{}`, `{"roster":null}`} {
		rec := call(r, http.MethodPatch, patch, "member-creator_docs:share", body)
		if rec.Code != http.StatusBadRequest || !strings.Contains(rec.Body.String(), "roster-required") {
			t.Errorf("%s: %d %s", body, rec.Code, rec.Body)
		}
	}
	db.First(&row, "id = ?", link.ID)
	if len(row.Roster) == 0 {
		t.Error("a PATCH without the roster emptied the list")
	}

	if rec := call(r, http.MethodPatch, patch, "admin-boss_docs:share", `{"roster":[]}`); rec.Code != http.StatusOK {
		t.Errorf("an admin changes the names: %d %s", rec.Code, rec.Body)
	}

	// Un enlace de leer no tiene nombres que cambiar.
	read := create(`{"ttlHours":24}`)
	if rec := call(r, http.MethodPatch, "/api/v1/doc-shares/"+read.ID, "member-creator_docs:share", `{"roster":["Ana"]}`); rec.Code != http.StatusBadRequest {
		t.Errorf("names on a read link: %d %s", rec.Code, rec.Body)
	}

	// Caducado y revocado: 409, y la lista no cambia.
	expired := create(`{"ttlHours":24,"mode":"respond","roster":["Ana"]}`)
	db.Model(&domain.DocShare{}).Where("id = ?", expired.ID).Update("expires_at", time.Now().Add(-time.Minute))
	if rec := call(r, http.MethodPatch, "/api/v1/doc-shares/"+expired.ID, "member-creator_docs:share", `{"roster":["Bea"]}`); rec.Code != http.StatusConflict {
		t.Errorf("an expired link: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodDelete, patch, "member-creator_docs:share", ""); rec.Code != http.StatusNoContent {
		t.Fatalf("revoking: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodPatch, patch, "member-creator_docs:share", `{"roster":["Bea"]}`); rec.Code != http.StatusConflict ||
		!strings.Contains(rec.Body.String(), "share-closed") {
		t.Errorf("a revoked link: %d %s", rec.Code, rec.Body)
	}
	for _, id := range []string{expired.ID, link.ID} {
		db.First(&row, "id = ?", id)
		if strings.Contains(strings.Join(row.Roster, ","), "Bea") {
			t.Errorf("a closed link took the new names: %v", row.Roster)
		}
	}
	// Cerrado se dice antes que cualquier otra cosa, también en uno de leer.
	if rec := call(r, http.MethodDelete, "/api/v1/doc-shares/"+read.ID, "member-creator_docs:share", ""); rec.Code != http.StatusNoContent {
		t.Fatalf("revoking the read link: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodPatch, "/api/v1/doc-shares/"+read.ID, "member-creator_docs:share", `{"roster":["Ana"]}`); rec.Code != http.StatusConflict {
		t.Errorf("a revoked read link: %d %s", rec.Code, rec.Body)
	}
	// La escritura misma se niega con un enlace cerrado: es lo que frena un
	// revocar que llegue entre la lectura del servicio y la escritura.
	wrote, err := repository.NewDocShareRepository(db).UpdateRoster(link.ID, []string{"Bea"}, time.Now())
	if err != nil || wrote {
		t.Errorf("the repository wrote on a revoked link: %v %v", wrote, err)
	}
	db.First(&row, "id = ?", link.ID)
	if strings.Contains(strings.Join(row.Roster, ","), "Bea") {
		t.Errorf("the repository changed a revoked link: %v", row.Roster)
	}
}
