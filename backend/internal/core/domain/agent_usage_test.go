package domain

import (
	"strings"
	"testing"
)

func TestAgentProvenanceNormalizers(t *testing.T) {
	if got := NormalizeAgentSkillVersion(" V33 "); got != "v33" {
		t.Fatalf("got %q, want v33", got)
	}
	if got := NormalizeAgentSkillVersion("uninstalled"); got != "uninstalled" {
		t.Fatalf("got %q, want uninstalled", got)
	}
	if got := NormalizeAgentSkillVersion("bad space"); got != "" {
		t.Fatalf("expected invalid skill version to be rejected, got %q", got)
	}
	if got := NormalizeAgentSkillVersion(strings.Repeat("v", 33)); got != "" {
		t.Fatalf("expected >32 char skill version to be rejected, got %q", got)
	}

	if got := NormalizeAgentHarnessVersion(" 1.42.0+build.1 "); got != "1.42.0+build.1" {
		t.Fatalf("got %q, want 1.42.0+build.1", got)
	}
	if got := NormalizeAgentHarnessVersion("bad\nversion"); got != "" {
		t.Fatalf("expected newline harness version to be rejected, got %q", got)
	}
	if got := NormalizeAgentHarnessVersion(strings.Repeat("1", 41)); got != "" {
		t.Fatalf("expected >40 char harness version to be rejected, got %q", got)
	}

	if got := NormalizeAgentHarnessAgent(" Reviewer "); got != "reviewer" {
		t.Fatalf("got %q, want reviewer", got)
	}
	if got := NormalizeAgentHarnessAgent("1bad"); got != "" {
		t.Fatalf("expected leading digit agent to be rejected, got %q", got)
	}
	if got := NormalizeAgentHarnessAgent(strings.Repeat("a", 41)); got != "" {
		t.Fatalf("expected >40 char harness agent to be rejected, got %q", got)
	}

	for raw, want := range map[string]string{
		"":                "",
		"skillVersion":    AgentGroupSkillVersion,
		"skill_version":   AgentGroupSkillVersion,
		"harnessAgent":    AgentGroupHarnessAgent,
		"harness_agent":   AgentGroupHarnessAgent,
		"harnessVersion":  AgentGroupHarnessVersion,
		"harness_version": AgentGroupHarnessVersion,
	} {
		got, ok := NormalizeAgentUsageGroupBy(raw)
		if !ok || got != want {
			t.Fatalf("NormalizeAgentUsageGroupBy(%q) = (%q, %v), want (%q, true)", raw, got, ok, want)
		}
	}
	if got, ok := NormalizeAgentUsageGroupBy("unknown"); ok || got != "" {
		t.Fatalf("expected unknown groupBy to be rejected, got (%q, %v)", got, ok)
	}
}
