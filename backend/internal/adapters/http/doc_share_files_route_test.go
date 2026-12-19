package http

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"net/textproto"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/mediacore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

type countingPutter struct{ n int64 }

func (p *countingPutter) Enabled() bool { return true }

func (p *countingPutter) Put(_ context.Context, _, _ string, _ []byte) error {
	atomic.AddInt64(&p.n, 1)
	return nil
}

func countingMediaCore(t *testing.T) (*mediacore.Client, *countingPutter) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "image/webp")
		w.Header().Set("X-Media-Extension", "webp")
		_, _ = w.Write([]byte("webp"))
	}))
	t.Cleanup(srv.Close)
	return mediacore.New(srv.URL), &countingPutter{}
}

func answerWithFiles(t *testing.T, r http.Handler, token, pageID, point string, files int) *httptest.ResponseRecorder {
	t.Helper()
	var body bytes.Buffer
	w := multipart.NewWriter(&body)
	for k, v := range map[string]string{"pageId": pageID, "point": point, "name": "Ana", "verdict": "approve"} {
		_ = w.WriteField(k, v)
	}
	for i := 0; i < files; i++ {
		h := textproto.MIMEHeader{}
		h.Set("Content-Disposition", fmt.Sprintf(`form-data; name="file"; filename="foto%d.png"`, i))
		h.Set("Content-Type", "image/png")
		part, _ := w.CreatePart(h)
		part.Write([]byte("\x89PNG\r\n\x1a\n-png-"))
	}
	w.Close()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/shared-docs/messages", &body)
	req.Header.Set("Content-Type", w.FormDataContentType())
	if token != "" {
		req.Header.Set(handler.DocShareHeader, token)
	}
	req.Header.Set(handler.DocResponderHeader, strings.Repeat("k", 43))
	rec := httptest.NewRecorder()
	r.ServeHTTP(rec, req)
	return rec
}

// Un sí con dos fotos sólo entra con el enlace firmado, vivo, de responder y
// de esa página. Sin token, con uno manipulado, con uno de leer, revocado o de
// otra página: no se escribe nada y **no se sube ningún fichero**. Con el
// bueno, entran los dos, en orden; cada uno se baja por su número, sólo con un
// enlace que ve el mensaje, y el dueño lo baja con su sesión.
//
// Roturas que atrapa: perder el voto que viaja con los ficheros; aceptar uno de leer o
// revocado; atar la respuesta a una página fuera del árbol del enlace; servir
// el fichero a un enlace de otra página.
func TestAnswerFilesOnlyGoThroughALiveRespondLinkOfThatPage(t *testing.T) {
	db := docShareDB(t)
	media, putter := countingMediaCore(t)
	uploads := &putter.n
	r := shareRouterWith(t, db, media, putter)
	sp := &domain.TaskSpace{OrgID: "org1", Name: "Proteus"}
	db.Create(sp)
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Apps"}
	db.Create(l)
	docs := repository.NewDocRepository(db)
	p, err := docs.CreatePage("org1", domain.DocOwnerList, l.ID,
		domain.CreateDocPageRequest{Title: "Propuesta", Body: "- [[1 aprobar]] Portada nueva"}, "u-org1")
	if err != nil {
		t.Fatal(err)
	}
	other, err := docs.CreatePage("org1", domain.DocOwnerList, l.ID,
		domain.CreateDocPageRequest{Title: "Otra", Body: "- [[1 aprobar]] Otra cosa"}, "u-org1")
	if err != nil {
		t.Fatal(err)
	}
	share := func(page *domain.DocPage, body string) domain.DocShareResponse {
		rec := call(r, http.MethodPost, "/api/v1/docs/list/"+l.ID+"/pages/"+page.ID+"/shares", "org1_docs:share", body)
		if rec.Code != http.StatusCreated {
			t.Fatalf("sharing: %d %s", rec.Code, rec.Body)
		}
		var out struct {
			Data domain.DocShareResponse `json:"data"`
		}
		_ = json.Unmarshal(rec.Body.Bytes(), &out)
		return out.Data
	}
	respond := `{"ttlHours":24,"mode":"respond","audience":"Equipo"}`
	good := share(p, respond)
	readOnly := share(p, `{"ttlHours":24}`)
	revoked := share(p, respond)
	if rec := call(r, http.MethodDelete, "/api/v1/doc-shares/"+revoked.ID, "org1_docs:share", ""); rec.Code >= 300 {
		t.Fatalf("revoking: %d %s", rec.Code, rec.Body)
	}
	elsewhere := share(other, respond)

	for _, c := range []struct {
		what, token string
		want        int
	}{
		{"no token", "", http.StatusNotFound},
		{"a forged token", good.ID + ".forged", http.StatusNotFound},
		{"a tampered signature", good.Link[:len(good.Link)-2] + "xx", http.StatusNotFound},
		{"a read link", readOnly.Link, http.StatusForbidden},
		{"a revoked link", revoked.Link, http.StatusNotFound},
		{"a link of another page", elsewhere.Link, http.StatusNotFound},
	} {
		if rec := answerWithFiles(t, r, c.token, p.ID, "1", 2); rec.Code != c.want {
			t.Errorf("%s: %d %s", c.what, rec.Code, rec.Body)
		}
	}
	var n int64
	db.Model(&domain.DocPointMessage{}).Count(&n)
	if *uploads != 0 || n != 0 {
		t.Fatalf("a refused answer left %d messages and uploaded %d files", n, *uploads)
	}

	rec := answerWithFiles(t, r, good.Link, p.ID, "1", 2)
	var got struct {
		Data domain.PublicPointMessage `json:"data"`
	}
	_ = json.Unmarshal(rec.Body.Bytes(), &got)
	if rec.Code != http.StatusCreated || len(got.Data.Attachments) != 2 || got.Data.Attachments[1].FileName != "foto1.webp" || *uploads != 2 ||
		got.Data.Verdict == nil || *got.Data.Verdict != "approve" {
		t.Fatalf("a yes with two photos: %d %s (uploaded %d)", rec.Code, rec.Body, *uploads)
	}
	var files int64
	db.Model(&domain.DocPointMessageFile{}).Where("message_id = ? AND ip_hash <> ''", got.Data.ID).Count(&files)
	if files != 2 {
		t.Fatalf("%d files stored with the message", files)
	}
	// Sin almacén configurado, quien puede verlo llega hasta el almacén
	// (503); quien no, 404 antes.
	for _, c := range []struct {
		token string
		n     string
		want  int
	}{
		{good.Link, "1", http.StatusServiceUnavailable},
		{good.Link, "2", http.StatusNotFound},
		{elsewhere.Link, "0", http.StatusNotFound},
	} {
		rec := publicCall(r, http.MethodGet, "/api/v1/shared-docs/messages/"+got.Data.ID+"/attachments/"+c.n, c.token, "", "")
		if rec.Code != c.want {
			t.Errorf("file %s with %q: %d %s", c.n, c.token, rec.Code, rec.Body)
		}
	}
	if rec := call(r, http.MethodGet, "/api/v1/doc-point-messages/"+got.Data.ID+"/attachments/1", "org2_", ""); rec.Code != http.StatusNotFound {
		t.Errorf("an outsider downloads a file: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodGet, "/api/v1/doc-point-messages/"+got.Data.ID+"/attachments/1", "org1_", ""); rec.Code != http.StatusServiceUnavailable {
		t.Errorf("the owner downloads a file: %d %s", rec.Code, rec.Body)
	}
}
