package handler

import (
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestOpenTaskFilterParsesSpaceAndListIDs(t *testing.T) {
	req := httptest.NewRequest(
		http.MethodGet,
		"/api/v1/tasks/?origin=any&status=all&spaceId=%20sp-1%20&listId=%20li-2%20",
		nil,
	)
	f := openTaskFilter(req, "u-1")
	if !f.IncludeClosed {
		t.Fatal("expected IncludeClosed=true for status=all")
	}
	if f.SpaceID != "sp-1" {
		t.Fatalf("expected SpaceID=sp-1, got %q", f.SpaceID)
	}
	if f.ListID != "li-2" {
		t.Fatalf("expected ListID=li-2, got %q", f.ListID)
	}
}
