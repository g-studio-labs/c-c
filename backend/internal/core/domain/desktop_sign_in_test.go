package domain

import "testing"

// El vector del apéndice B de RFC 7636: con este verifier, este challenge.
//
// **El mismo vector va en el core** (`core/src/browser_sign_in.rs`,
// `pkce_matches_the_rfc_vector`, fase 3 de command-and-control-632), como
// `TestSessionVector`: la app calcula el challenge y el servidor lo comprueba,
// y si uno de los dos cambia de forma de calcularlo, nadie entra. Si se toca
// uno, se toca el otro.
const (
	RFC7636Verifier  = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
	RFC7636Challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
)

// Roturas que atrapa: base64 con relleno o el estándar (`+/`); otro hash.
func TestTheRFC7636VectorMatches(t *testing.T) {
	if got := PKCEChallengeS256(RFC7636Verifier); got != RFC7636Challenge {
		t.Fatalf("challenge %q, el RFC dice %q", got, RFC7636Challenge)
	}
	if !ValidPKCEVerifier(RFC7636Verifier) {
		t.Fatal("el verifier del RFC no se da por válido")
	}
}

// RFC 7636 §4.1: de 43 a 128 caracteres de `[A-Za-z0-9-._~]`. Roturas que
// atrapa: aceptar cortos, largos o fuera del alfabeto.
func TestAVerifierIsWhatTheRFCSays(t *testing.T) {
	long := make([]byte, 129)
	for i := range long {
		long[i] = 'a'
	}
	for v, want := range map[string]bool{
		RFC7636Verifier:         true,
		string(long[:43]):       true,
		string(long[:128]):      true,
		string(long[:42]):       false,
		string(long):            false,
		string(long[:42]) + "+": false,
		string(long[:42]) + "=": false,
		string(long[:42]) + "~": true,
	} {
		if got := ValidPKCEVerifier(v); got != want {
			t.Errorf("%q (%d) → %v", v, len(v), got)
		}
	}
}
