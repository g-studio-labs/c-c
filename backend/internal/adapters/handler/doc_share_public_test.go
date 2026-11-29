package handler

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// Una oficina con diez personas detrás de la misma IP, sondeando cada 20 s
// durante una hora, no choca con el tope; una sola que sondea cada segundo,
// sí.
//
// Rotura que atrapa: limitar la lectura sólo por IP (o por enlace), o con un
// tope por persona por debajo del ritmo del sondeo.
func TestTheNATOfficeIsNotThrottled(t *testing.T) {
	h := &docShareHandler{limiter: newIngestLimiter()}
	clock := time.Date(2026, 11, 28, 9, 0, 0, 0, time.UTC)
	h.limiter.now = func() time.Time { return clock }
	const ip = "203.0.113.7"
	for tick := 0; tick < 180; tick++ {
		for person := 0; person < 10; person++ {
			key := strings.Repeat(string(rune('a'+person)), 64)
			if !h.limitRead("share-1", key, ip) {
				t.Fatalf("person %d was throttled at minute %d", person, tick/3)
			}
		}
		clock = clock.Add(20 * time.Second)
	}

	h = &docShareHandler{limiter: newIngestLimiter()}
	h.limiter.now = func() time.Time { return clock }
	throttled := false
	for s := 0; s < 3600 && !throttled; s++ {
		throttled = !h.limitRead("share-1", strings.Repeat("z", 64), ip)
		clock = clock.Add(time.Second)
	}
	if !throttled {
		t.Fatal("one browser polling every second for an hour was never throttled")
	}
}

func postAnswer(h *docShareHandler, body string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(http.MethodPost, "/api/v1/shared-docs/messages", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	h.PublicRespond(rec, req)
	return rec
}

// La puerta de escribir no acepta campos que no son los suyos: un cliente que
// mande `pointHash` o `shareId` creyendo que cuentan se entera.
func TestUnknownFieldsAreRejected(t *testing.T) {
	h := &docShareHandler{limiter: newIngestLimiter()}
	rec := postAnswer(h, `{"pageId":"p","point":"1.1","name":"Ana","verdict":"approve","pointHash":"abc"}`)
	if rec.Code != http.StatusBadRequest || !strings.Contains(rec.Body.String(), "pointHash") {
		t.Fatalf("an unknown field: %d %s", rec.Code, rec.Body)
	}
}

// Una respuesta sin fichero de más de 16 KB es un 413, antes de mirar nada.
func TestAnAnswerBodyOver16KBIs413(t *testing.T) {
	h := &docShareHandler{limiter: newIngestLimiter()}
	rec := postAnswer(h, `{"pageId":"p","point":"1.1","name":"Ana","body":"`+strings.Repeat("x", 16<<10)+`"}`)
	if rec.Code != http.StatusRequestEntityTooLarge {
		t.Fatalf("a 16 KB answer: %d %s", rec.Code, rec.Body)
	}
}

// El fichero de una respuesta va siempre como descarga, sin olfatear y en
// caja de arena; y un SVG o un HTML, como bytes opacos.
func TestAnOutsideFileIsServedAsAnAttachmentInASandbox(t *testing.T) {
	for ct, want := range map[string]string{
		"image/jpeg": "image/jpeg", "image/svg+xml": "application/octet-stream", "text/html": "application/octet-stream",
	} {
		rec := httptest.NewRecorder()
		setUntrustedFileHeaders(rec, ct, "a\"b.jpg")
		h := rec.Header()
		if h.Get("Content-Type") != want || h.Get("X-Content-Type-Options") != "nosniff" ||
			!strings.HasPrefix(h.Get("Content-Disposition"), "attachment;") ||
			!strings.Contains(h.Get("Content-Security-Policy"), "sandbox") ||
			strings.Contains(h.Get("Content-Disposition"), `a"b`) {
			t.Errorf("%s: %v", ct, h)
		}
	}
}
