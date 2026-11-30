package handler

import (
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// Quien no es miembro de la organización no lee su mapa de autoridad: ni el
// modo, ni las reglas, ni lo que los agentes hicieron solos. 404, como con
// cualquier cosa ajena. El servicio va nulo a propósito: si alguna ruta pasa
// de `authorizeOrg`, tropieza con él y la prueba cae en vez de contestar.
//
// Roturas que atrapa: quitar `authorizeOrg` de `Mode`, `Rules` o `ListActions`
// (cualquier usuario sabría si otra organización está en sombra y qué reglas
// tiene); o que `authorizeOrg` deje pasar a quien no es miembro.
func TestAnOutsiderDoesNotReadAnotherOrgsAuthorityMap(t *testing.T) {
	h := NewAuthorityHandler(nil)
	outsider := member("org-2", domain.OrgRoleAdmin)
	for name, call := range map[string]func(http.ResponseWriter, *http.Request){
		"mode": h.Mode, "rules": h.Rules, "actions": h.ListActions,
	} {
		func() {
			defer func() {
				if recover() != nil {
					t.Errorf("%s de otra organización llegó al servicio: no miró la pertenencia", name)
				}
			}()
			rec := httptest.NewRecorder()
			call(rec, callReq(http.MethodGet, "/x?orgId=org-1", nil, outsider, nil))
			if rec.Code != http.StatusNotFound {
				t.Errorf("%s de otra organización → %d, se esperaba 404", name, rec.Code)
			}
		}()
	}
}
