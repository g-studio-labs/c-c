package domain

import (
	"encoding/json"
	"testing"
)

// A token with its own identity ("sf") signs with it, and the request body can
// neither set another nor remove it (command-and-control-647).
func TestTokenIdentityIsNotSetByTheBody(t *testing.T) {
	sf := &ClaimsJWT{ViaToken: true, AgentName: "sf", AgentHost: "sf"}

	// The client tries to pick another name: the JSON never reaches AgentStamp.Name.
	var sent AgentStamp
	if err := json.Unmarshal([]byte(`{"name":"jose","role":"builder","session":"s1"}`), &sent); err != nil {
		t.Fatal(err)
	}
	if got := AgentStampFor(sf, &sent); got.Name != "sf" || got.Role != "builder" {
		t.Fatalf("the body changed the identity: %+v", got)
	}
	// Even if the value reaches the struct some other way, the token wins.
	if got := AgentStampFor(sf, &AgentStamp{Name: "jose"}); got.Name != "sf" {
		t.Fatalf("the client won: %+v", got)
	}
	// Without `agent` in the body the identity is still there.
	if got := AgentStampFor(sf, nil); got.Name != "sf" {
		t.Fatalf("identity lost without a body: %+v", got)
	}
	// A token without identity cannot invent one.
	if got := AgentStampFor(&ClaimsJWT{ViaToken: true}, &AgentStamp{Name: "sf"}); got.Name != "" {
		t.Fatalf("a personal token declared itself sf: %+v", got)
	}
	// The app keeps signing as the person.
	if got := AgentStampFor(&ClaimsJWT{AgentName: "sf"}, nil); got != nil {
		t.Fatalf("the app signed as an agent: %+v", got)
	}
	// And the signature shows it.
	if s := SignedByAgent(ViaMCP, "Jose Guzman", AgentStamp{Name: "sf"}); s == nil || s.Name != "sf" || s.Of != "Jose Guzman" {
		t.Fatalf("signature: %+v", s)
	}
}

// The token id rides from the claims onto the stamp, and only from there: it
// is what ties a line to the exact credential (command-and-control-669).
func TestTheStampCarriesTheTokenTheRequestCameWith(t *testing.T) {
	c := &ClaimsJWT{ViaToken: true, AgentName: "foundry-ana", AgentTokenID: "tok-1"}
	var sent AgentStamp
	if err := json.Unmarshal([]byte(`{"tokenId":"tok-9","TokenID":"tok-9","role":"builder"}`), &sent); err != nil {
		t.Fatal(err)
	}
	if got := AgentStampFor(c, &sent); got.TokenID != "tok-1" {
		t.Fatalf("token id: %+v", got)
	}
	if got := AgentStampFor(c, nil); got.TokenID != "tok-1" {
		t.Fatalf("token id without a body: %+v", got)
	}
	if name, token := StampedAgent(ViaApp, AgentStampFor(c, nil)); name != "" || token != "" {
		t.Fatalf("an app line got an agent: %q %q", name, token)
	}
	if name, token := StampedAgent(ViaMCP, AgentStampFor(c, nil)); name != "foundry-ana" || token != "tok-1" {
		t.Fatalf("an agent line lost its agent: %q %q", name, token)
	}
}
