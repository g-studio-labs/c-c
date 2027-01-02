package http_test

import (
	"bytes"
	"encoding/json"
	"io"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"net/url"
	"reflect"
	"testing"

	"github.com/go-chi/chi/v5"

	adapterhttp "github.com/guz-studio/cac/backend/internal/adapters/http"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// A tenant files a report with its own labels and finds it by them. It never
// receives the tags the team puts on the card, and a tenant that sends none
// gets the same answer as before they existed.
func TestTenantLabels(t *testing.T) {
	db, cleanup := e2eDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.TaskTag{}, &domain.TaskTagLink{}); err != nil {
		t.Fatal(err)
	}
	org := &domain.Organization{Name: "Labels Org", Slug: "labels-org"}
	org.ID = "org-labels"
	if err := db.Create(org).Error; err != nil {
		t.Fatal(err)
	}
	mkProject(t, db, "proj-shop", "shop", org.ID, "pk_shop")
	mkProject(t, db, "proj-other", "other", org.ID, "pk_other")
	known := &domain.TaskTag{OrgID: org.ID, Name: "factura"}
	known.ID = "tag-known"
	if err := db.Create(known).Error; err != nil {
		t.Fatal(err)
	}

	r := chi.NewRouter()
	adapterhttp.InitReportRoutes(db, r, events.NewHub())
	srv := httptest.NewServer(r)
	defer srv.Close()

	call := func(req *http.Request, key string, want int) map[string]any {
		t.Helper()
		req.Header.Set("X-Ingest-Key", key)
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		body, _ := io.ReadAll(resp.Body)
		var envelope struct{ Data map[string]any }
		if err := json.Unmarshal(body, &envelope); err != nil || resp.StatusCode != want {
			t.Fatalf("%s %s = %d %s", req.Method, req.URL, resp.StatusCode, body)
		}
		return envelope.Data
	}
	file := func(key string, fields url.Values) string {
		t.Helper()
		var body bytes.Buffer
		form := multipart.NewWriter(&body)
		for name, values := range fields {
			for _, v := range values {
				_ = form.WriteField(name, v)
			}
		}
		form.Close()
		req, _ := http.NewRequest(http.MethodPost, srv.URL+"/ingest/v1/reports", &body)
		req.Header.Set("Content-Type", form.FormDataContentType())
		created := call(req, key, http.StatusCreated)
		if _, leaked := created["tags"]; leaked {
			t.Error("the answer to filing a report changed")
		}
		id, _ := created["id"].(string)
		return id
	}
	get := func(key, path string) map[string]any {
		t.Helper()
		req, _ := http.NewRequest(http.MethodGet, srv.URL+"/api/v1/reports"+path, nil)
		return call(req, key, http.StatusOK)
	}
	found := func(key string, filter url.Values) []string {
		t.Helper()
		var ids []string
		items, _ := get(key, "/?"+filter.Encode())["items"].([]any)
		for _, item := range items {
			ids = append(ids, item.(map[string]any)["id"].(string))
		}
		return ids
	}

	tagged := file("pk_shop", url.Values{"title": {"tagged"}, "area": {"Facturas"}, "tags": {"Factura", "WhatsApp", "factura"}})
	plain := file("pk_shop", url.Values{"title": {"plain"}, "area": {"Carrito"}})
	foreign := file("pk_other", url.Values{"title": {"foreign"}, "area": {"Facturas"}, "tags": {"WhatsApp"}})

	tasks := repository.NewTaskRepository(db)
	onCard, err := tasks.TagsOf(tagged)
	if err != nil || len(onCard) != 2 || onCard[0].Name != "WhatsApp" && onCard[1].Name != "WhatsApp" {
		t.Fatalf("tags on the card = %v, %v", onCard, err)
	}
	if onCard[0].ID != known.ID && onCard[1].ID != known.ID {
		t.Error("a second «Factura» was created instead of reusing the one of the organization")
	}
	internal := &domain.TaskTag{OrgID: org.ID, Name: "internal note"}
	internal.ID = "tag-internal"
	if err := tasks.CreateTag(internal); err != nil {
		t.Fatal(err)
	}
	for _, id := range []string{tagged, plain} {
		if err := tasks.SetTags(id, []string{internal.ID}); err != nil {
			t.Fatal(err)
		}
	}

	if got := get("pk_shop", "/"+tagged)["tags"]; !reflect.DeepEqual(got, []any{"Factura", "WhatsApp"}) {
		t.Errorf("detail tags = %v, want only what the tenant sent", got)
	}
	if _, present := get("pk_shop", "/"+plain)["tags"]; present {
		t.Error("the detail of a report without tags changed")
	}
	items, _ := get("pk_shop", "/")["items"].([]any)
	if len(items) != 2 {
		t.Fatalf("list = %d", len(items))
	}
	for _, raw := range items {
		item := raw.(map[string]any)
		tags, present := item["tags"]
		if item["id"] == plain && present {
			t.Error("the list item of a report without tags changed")
		}
		if item["id"] == tagged && !reflect.DeepEqual(tags, []any{"Factura", "WhatsApp"}) {
			t.Errorf("list tags = %v", tags)
		}
	}

	for _, tc := range []struct {
		key    string
		filter url.Values
		want   []string
	}{
		{"pk_shop", url.Values{"area": {"Facturas"}}, []string{tagged}},
		{"pk_shop", url.Values{"tag": {"WhatsApp"}}, []string{tagged}},
		{"pk_shop", url.Values{"tag": {"WhatsApp"}, "area": {"Carrito"}}, nil},
		{"pk_shop", url.Values{"tag": {"internal note"}}, nil},
		{"pk_other", url.Values{"tag": {"WhatsApp"}}, []string{foreign}},
	} {
		if got := found(tc.key, tc.filter); !reflect.DeepEqual(got, tc.want) {
			t.Errorf("%s %v = %v, want %v", tc.key, tc.filter, got, tc.want)
		}
	}
}
