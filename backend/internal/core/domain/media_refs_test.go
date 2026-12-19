package domain

import (
	"slices"
	"testing"
)

func TestKeyFromBucketURL(t *testing.T) {
	cases := map[string]string{
		"https://guz-reports-media.s3.mx-central-1.amazonaws.com/tasks/t1/file.png":            "tasks/t1/file.png",
		"https://guz-reports-media.s3.mx-central-1.amazonaws.com/tasks/t1/my%20shot.png":       "tasks/t1/my shot.png",
		"https://guz-reports-media.s3.mx-central-1.amazonaws.com/docs/d1/a.webp?X-Amz=1#h":  "docs/d1/a.webp",
		"/api/v1/tasks/1/attachments/2/raw":                                                    "",
		"":                                                                                     "",
	}
	for in, want := range cases {
		if got := KeyFromBucketURL(in); got != want {
			t.Errorf("KeyFromBucketURL(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestExtractMediaCitationIDs(t *testing.T) {
	body := `
![task](/api/v1/tasks/t-1/attachments/att-task/raw)
![doc](/api/v1/docs/d-1/attachments/att-doc/raw)
[note](/api/v1/notes/n-1/attachments/att-note/raw)
![chat](/api/v1/task-spaces/sp-1/chat/attachments/att-chat/raw)
![dm](/api/v1/dm/dm-1/attachments/att-dm/raw)
![post](/api/v1/posts/attachments/att-post/raw)
![shared](/api/v1/shared-docs/attachments/att-shared)
/api/v1/shared-docs/attachments/att-q?download=1
/api/v1/shared-docs/attachments/att-frag#top
[/api/v1/shared-docs/attachments/att-bracket]
` + "`/api/v1/shared-docs/attachments/att-tick`" + `
/api/v1/shared-docs/attachments/att-slash\tail
![dup](/api/v1/tasks/t-1/attachments/att-task/raw)
`
	got := ExtractMediaCitationIDs(body)
	want := []string{"att-task", "att-doc", "att-note", "att-chat", "att-dm", "att-post", "att-shared", "att-q", "att-frag", "att-bracket", "att-tick", "att-slash"}
	if !slices.Equal(got, want) {
		t.Fatalf("ExtractMediaCitationIDs = %v, want %v", got, want)
	}
}

func TestExtractMediaKeys(t *testing.T) {
	body := `
legacy: https://guz-reports-media.s3.mx-central-1.amazonaws.com/tasks/t1/legacy%20shot.webp?v=1
markdown: ![img](docs/d1/diagram.png)
raw: "notes/n1/photo.jpg"
chat: chat/sp1/clip.webp
ignored: https://example.com/some/tasks/not-ours.png
`
	got := ExtractMediaKeys(body, DefaultMediaSweepPrefixes)
	for _, want := range []string{
		"tasks/t1/legacy%20shot.webp",
		"tasks/t1/legacy shot.webp",
		"docs/d1/diagram.png",
		"notes/n1/photo.jpg",
		"chat/sp1/clip.webp",
	} {
		if !slices.Contains(got, want) {
			t.Fatalf("missing %q in %v", want, got)
		}
	}
	if slices.Contains(got, "tasks/not-ours.png") {
		t.Fatalf("unexpected match from unrelated URL: %v", got)
	}
}
