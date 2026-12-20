package domain

import "testing"

func TestDocPageURLBuildsCanonicalLink(t *testing.T) {
	got := DocPageURL(DocOwnerSpace, "sp-1", "pg-1")
	want := "/tasks?doc=space:sp-1&page=pg-1"
	if got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
}

func TestRedactInternalDocLinksStripsTitlesAndURLs(t *testing.T) {
	cases := []struct {
		name  string
		input string
		want  string
	}{
		{
			name:  "markdown link with canonical url",
			input: "See [Secret Production Runbook](/tasks?doc=space:11111111-1111-1111-1111-111111111111&page=22222222-2222-2222-2222-222222222222) for steps.",
			want:  "See [internal doc] for steps.",
		},
		{
			name:  "markdown link with /app prefix and full origin",
			input: "Check [Internal Postmortem](https://cac.example.com/app/tasks?doc=list:l1&page=p1).",
			want:  "Check [internal doc].",
		},
		{
			name:  "markdown link with escaped brackets from mcp",
			input: `See [Deploy \[Prod\] Runbook](/tasks?doc=space:11111111-1111-1111-1111-111111111111&page=22222222-2222-2222-2222-222222222222) now.`,
			want:  "See [internal doc] now.",
		},
		{
			name:  "markdown link with unmatched escaped bracket",
			input: `See [Deploy \[Prod Runbook](/tasks?doc=space:sp1&page=p1) now.`,
			want:  "See [internal doc] now.",
		},
		{
			name:  "markdown link with nested brackets",
			input: "See [Deploy [Prod] Runbook](/tasks?doc=space:sp1&page=p1) now.",
			want:  "See [internal doc] now.",
		},
		{
			name:  "same-line external link before escaped internal link is preserved",
			input: `Read [Public](https://example.com) and [Secret \[Prod\]](/tasks?doc=space:sp1&page=22222222-2222-2222-2222-222222222222).`,
			want:  "Read [Public](https://example.com) and [internal doc].",
		},
		{
			name:  "docs and /app/docs routes in markdown and bare urls",
			input: "Open [Internal Guide](/docs?doc=space:sp1&page=p1) and https://cac.example.com/app/docs?doc=list:l1&page=p2",
			want:  "Open [internal doc] and [internal doc]",
		},
		{
			name:  "page uuid query without doc param",
			input: "See [Secret Page](/tasks?page=22222222-2222-2222-2222-222222222222) and /docs?tab=overview&page=33333333-3333-3333-3333-333333333333",
			want:  "See [internal doc] and [internal doc]",
		},
		{
			name:  "markdown link with commonmark title",
			input: `See [Secret Title](/tasks?doc=space:sp1&page=p1 "Private Tooltip") and [Another](/app/docs?page=22222222-2222-2222-2222-222222222222 'Single Tooltip').`,
			want:  "See [internal doc] and [internal doc].",
		},
		{
			name:  "bare internal doc url",
			input: "Link: /tasks?doc=folder:f1&page=p9",
			want:  "Link: [internal doc]",
		},
		{
			name:  "bracketed page uuid token",
			input: "See [[22222222-2222-2222-2222-222222222222]] here.",
			want:  "See [internal doc] here.",
		},
		{
			name:  "preserves external links and point markers",
			input: "Docs at [Example](https://example.com/help) and [[1.1 approve]].",
			want:  "Docs at [Example](https://example.com/help) and [[1.1 approve]].",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := RedactInternalDocLinks(tc.input); got != tc.want {
				t.Fatalf("got %q, want %q", got, tc.want)
			}
		})
	}
}
