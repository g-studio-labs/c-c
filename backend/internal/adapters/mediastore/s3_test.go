package mediastore

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/aws/aws-sdk-go-v2/aws"
	"github.com/aws/aws-sdk-go-v2/credentials"
	"github.com/aws/aws-sdk-go-v2/service/s3"
)

func TestPutRejectsDisabledStoreAndEmptyKey(t *testing.T) {
	var nilStore *Store
	if err := nilStore.Put(context.Background(), "k", "image/webp", []byte("x")); !errors.Is(err, ErrDisabled) {
		t.Fatalf("nil store: got %v, want ErrDisabled", err)
	}
	empty := &Store{}
	if err := empty.Put(context.Background(), "k", "image/webp", []byte("x")); !errors.Is(err, ErrDisabled) {
		t.Fatalf("disabled store: got %v, want ErrDisabled", err)
	}
	called := false
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		called = true
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	client := s3.New(s3.Options{
		Region:       "mx-central-1",
		BaseEndpoint: aws.String(srv.URL),
		UsePathStyle: true,
		Credentials:  credentials.NewStaticCredentialsProvider("ak", "sk", ""),
	})
	s := &Store{client: client, bucket: "b"}
	if err := s.Put(context.Background(), "", "image/webp", []byte("x")); err == nil || called {
		t.Fatalf("empty key must return an error without calling S3: err=%v called=%v", err, called)
	}
}

func TestPutUploadsObjectWithContentType(t *testing.T) {
	var gotMethod, gotPath, gotCT, gotBody string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotMethod = r.Method
		gotPath = r.URL.Path
		gotCT = r.Header.Get("Content-Type")
		b, _ := io.ReadAll(r.Body)
		gotBody = string(b)
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	client := s3.New(s3.Options{
		Region:       "mx-central-1",
		BaseEndpoint: aws.String(srv.URL),
		UsePathStyle: true,
		Credentials:  credentials.NewStaticCredentialsProvider("ak", "sk", ""),
	})
	s := &Store{client: client, bucket: "guz-reports-media"}
	err := s.Put(context.Background(), "org/acme/project/app/rep-1/shot.webp", "image/webp", []byte("webp-payload"))
	if err != nil {
		t.Fatal(err)
	}
	if gotMethod != http.MethodPut || !strings.HasSuffix(gotPath, "/guz-reports-media/org/acme/project/app/rep-1/shot.webp") {
		t.Fatalf("unexpected request %s %s", gotMethod, gotPath)
	}
	if gotCT != "image/webp" || gotBody != "webp-payload" {
		t.Fatalf("got ct=%q body=%q", gotCT, gotBody)
	}
}

func newMockS3Store(t *testing.T, handler http.HandlerFunc) *Store {
	t.Helper()
	srv := httptest.NewServer(handler)
	t.Cleanup(srv.Close)

	cfg := aws.Config{
		Region:      "mx-central-1",
		Credentials: credentials.NewStaticCredentialsProvider("test", "test", ""),
	}
	client := s3.NewFromConfig(cfg, func(o *s3.Options) {
		o.BaseEndpoint = aws.String(srv.URL)
		o.UsePathStyle = true
	})
	return newWithClient(client, "guz-reports-media")
}

func TestStoreListPaginatesAndParsesMetadata(t *testing.T) {
	t1 := time.Date(2026, 10, 1, 12, 0, 0, 0, time.UTC)
	t2 := time.Date(2026, 12, 1, 8, 30, 0, 0, time.UTC)
	var seenPrefixes []string
	var seenTokens []string

	store := newMockS3Store(t, func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet || r.URL.Path != "/guz-reports-media" {
			t.Fatalf("unexpected request: %s %s", r.Method, r.URL.String())
		}
		q := r.URL.Query()
		seenPrefixes = append(seenPrefixes, q.Get("prefix"))
		tok := q.Get("continuation-token")
		seenTokens = append(seenTokens, tok)

		w.Header().Set("Content-Type", "application/xml")
		if tok == "" {
			fmt.Fprintf(w, `<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <Name>guz-reports-media</Name>
  <Prefix>%s</Prefix>
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>page-2</NextContinuationToken>
  <Contents>
    <Key>tasks/t1/old.webp</Key>
    <LastModified>%s</LastModified>
    <Size>1234</Size>
  </Contents>
</ListBucketResult>`, q.Get("prefix"), t1.Format(time.RFC3339))
			return
		}
		fmt.Fprintf(w, `<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <Name>guz-reports-media</Name>
  <Prefix>%s</Prefix>
  <IsTruncated>false</IsTruncated>
  <Contents>
    <Key>tasks/t1/new.png</Key>
    <LastModified>%s</LastModified>
    <Size>5678</Size>
  </Contents>
</ListBucketResult>`, q.Get("prefix"), t2.Format(time.RFC3339))
	})

	got, err := store.List(context.Background(), "tasks/")
	if err != nil {
		t.Fatalf("List failed: %v", err)
	}
	if len(got) != 2 {
		t.Fatalf("got %d objects, want 2: %+v", len(got), got)
	}
	if got[0].Key != "tasks/t1/old.webp" || !got[0].LastModified.Equal(t1) || got[0].Size != 1234 {
		t.Fatalf("unexpected object[0]: %+v", got[0])
	}
	if got[1].Key != "tasks/t1/new.png" || !got[1].LastModified.Equal(t2) || got[1].Size != 5678 {
		t.Fatalf("unexpected object[1]: %+v", got[1])
	}
	if len(seenPrefixes) != 2 || seenPrefixes[0] != "tasks/" || seenPrefixes[1] != "tasks/" {
		t.Fatalf("unexpected prefixes: %v", seenPrefixes)
	}
	if len(seenTokens) != 2 || seenTokens[0] != "" || seenTokens[1] != "page-2" {
		t.Fatalf("unexpected continuation tokens: %v", seenTokens)
	}
}

func TestStoreDeleteAndDisabledBehavior(t *testing.T) {
	var mu sync.Mutex
	var deleted []string

	store := newMockS3Store(t, func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodDelete {
			t.Fatalf("unexpected method: %s", r.Method)
		}
		key := strings.TrimPrefix(r.URL.Path, "/guz-reports-media/")
		mu.Lock()
		deleted = append(deleted, key)
		mu.Unlock()
		w.WriteHeader(http.StatusNoContent)
	})

	if err := store.Delete(context.Background(), "", "docs/d1/a.webp", "notes/n1/b.png"); err != nil {
		t.Fatalf("Delete failed: %v", err)
	}
	if len(deleted) != 2 || deleted[0] != "docs/d1/a.webp" || deleted[1] != "notes/n1/b.png" {
		t.Fatalf("unexpected deleted keys: %v", deleted)
	}

	var disabled *Store
	if _, err := disabled.List(context.Background(), "tasks/"); !errors.Is(err, ErrDisabled) {
		t.Fatalf("disabled.List err = %v, want ErrDisabled", err)
	}
	if err := (&Store{}).Delete(context.Background(), "tasks/a"); !errors.Is(err, ErrDisabled) {
		t.Fatalf("empty.Delete err = %v, want ErrDisabled", err)
	}
}
