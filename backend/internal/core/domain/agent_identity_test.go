package domain

import (
	"encoding/json"
	"testing"
)

// Un token con identidad propia («sf») firma con ella, y el cuerpo de la
// petición no puede poner otra ni quitarla (command-and-control-647).
//
// Roturas que atrapa: que el nombre salga del `agent` que manda el cliente, o
// que un token con identidad pierda el nombre cuando el cliente no manda nada.
func TestTokenIdentityIsNotSetByTheBody(t *testing.T) {
	sf := &ClaimsJWT{ViaToken: true, AgentName: "sf", AgentHost: "sf"}

	// El cliente intenta ponerse otro nombre: el JSON no llega a AgentStamp.Name.
	var sent AgentStamp
	if err := json.Unmarshal([]byte(`{"name":"jose","role":"builder","session":"s1"}`), &sent); err != nil {
		t.Fatal(err)
	}
	if got := AgentStampFor(sf, &sent); got.Name != "sf" || got.Role != "builder" {
		t.Fatalf("el cuerpo cambió la identidad: %+v", got)
	}
	// Aunque el valor llegue a la estructura por otra vía, manda el token.
	if got := AgentStampFor(sf, &AgentStamp{Name: "jose"}); got.Name != "sf" {
		t.Fatalf("manda el cliente: %+v", got)
	}
	// Sin `agent` en el cuerpo, la identidad sigue ahí.
	if got := AgentStampFor(sf, nil); got.Name != "sf" {
		t.Fatalf("sin cuerpo se perdió: %+v", got)
	}
	// Un token sin identidad no se la puede inventar.
	if got := AgentStampFor(&ClaimsJWT{ViaToken: true}, &AgentStamp{Name: "sf"}); got.Name != "" {
		t.Fatalf("un token de persona se declaró «sf»: %+v", got)
	}
	// La app sigue firmando como la persona.
	if got := AgentStampFor(&ClaimsJWT{AgentName: "sf"}, nil); got != nil {
		t.Fatalf("la app firmó como agente: %+v", got)
	}
	// Y la firma lo enseña.
	if s := SignedByAgent(ViaMCP, "Jose Guzman", AgentStamp{Name: "sf"}); s == nil || s.Name != "sf" || s.Of != "Jose Guzman" {
		t.Fatalf("la firma: %+v", s)
	}
}
