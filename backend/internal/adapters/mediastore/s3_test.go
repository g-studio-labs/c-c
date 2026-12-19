package mediastore

import (
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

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
