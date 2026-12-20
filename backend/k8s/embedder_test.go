package k8s_test

import (
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

const embedderManifest = "../../embedder/k8s/embedder.yaml"

func embedderPolicy(t *testing.T, name string) doc {
	t.Helper()
	return find(t, docs(t, embedderManifest), "CiliumNetworkPolicy", name)
}

// With the disk full the kubelet evicts by priority and by ephemeral storage
// requested. The embedder must stay below cac-production and ask for disk, or
// it would be the one that survives over the app.
//
// Breakages it catches: giving it cac-production (or any priorityClassName);
// dropping its ephemeral-storage request; capping its ephemeral storage.
func TestTheEmbedderStaysBelowProductionAndAsksForDisk(t *testing.T) {
	d := find(t, docs(t, embedderManifest), "Deployment", "embedder")
	spec := m(d, "spec", "template", "spec")
	if got := m(spec, "priorityClassName"); got != nil {
		t.Fatalf("the embedder sets priorityClassName %v: it must stay at the default priority", got)
	}
	if asInt(m(d, "spec", "replicas")) != 1 {
		t.Fatalf("the embedder runs %v replicas, the plan says 1", m(d, "spec", "replicas"))
	}
	for _, c := range m(spec, "containers").([]any) {
		res := m(c, "resources")
		if m(res, "requests", "ephemeral-storage") == nil {
			t.Fatalf("%v does not request ephemeral storage", m(c, "name"))
		}
		if m(res, "limits", "ephemeral-storage") != nil {
			t.Fatalf("%v caps ephemeral storage: going over would evict it", m(c, "name"))
		}
		if m(res, "requests", "memory") != "1Gi" || m(res, "limits", "memory") != "2Gi" {
			t.Fatalf("%v memory bounds (%v / %v) do not match bge-m3 int8 budget on gstd (1Gi / 2Gi)",
				m(c, "name"), m(res, "requests", "memory"), m(res, "limits", "memory"))
		}
	}
}

// In Cilium a rule that selects an endpoint turns it default-deny for what is
// not named. A policy that selected cac-service would cut the Gateway off from
// the whole app (the mux trap, docs/grabacion.md). Only the embedder may be
// selected, and cac-service may only be named as a peer.
//
// Breakages it catches: an ingress or egress policy whose endpointSelector
// matches cac-service, in any deployed manifest; the embedder's ingress not
// naming cac-service (search would stop reaching it).
func TestNoPolicySelectsCacServiceAndTheEmbedderLetsItIn(t *testing.T) {
	files, err := filepath.Glob("*.yaml")
	if err != nil {
		t.Fatal(err)
	}
	files = append(files, embedderManifest, "../../transcriber/k8s/mux.yaml", "../../app/web/k8s.yaml")
	for _, f := range files {
		for _, d := range docs(t, f) {
			if d["kind"] != "CiliumNetworkPolicy" && d["kind"] != "NetworkPolicy" {
				continue
			}
			sel := m(d, "spec", "endpointSelector", "matchLabels")
			if d["kind"] == "NetworkPolicy" {
				sel = m(d, "spec", "podSelector", "matchLabels")
			}
			if labels, _ := sel.(doc); labels["app"] == "cac-service" {
				t.Errorf("%s: %v selects cac-service", f, m(d, "metadata", "name"))
			}
		}
	}

	ing := embedderPolicy(t, "embedder-ingress")
	if m(ing, "spec", "endpointSelector", "matchLabels", "app") != "embedder" {
		t.Fatal("the ingress policy does not select the embedder")
	}
	peers, hosts := 0, 0
	for _, r := range m(ing, "spec", "ingress").([]any) {
		froms, _ := m(r, "fromEndpoints").([]any)
		for _, from := range froms {
			if m(from, "matchLabels", "app") != "cac-service" {
				t.Errorf("the embedder lets %v in: only cac-service may", from)
			}
			peers++
		}
		if ents, _ := m(r, "fromEntities").([]any); len(ents) > 0 {
			for _, e := range ents {
				if e != "host" {
					t.Errorf("the embedder lets the entity %v in: only host (kubelet probes)", e)
				}
			}
			hosts++
		}
	}
	if peers != 1 || hosts != 1 {
		t.Fatalf("the ingress should name cac-service once and host once: %d, %d", peers, hosts)
	}
}

// The model is inside the image, so the embedder only needs DNS. Breakages it
// catches: an egress rule to the world, or to anything but kube-dns on 53.
func TestTheEmbedderOnlyTalksOutToDNS(t *testing.T) {
	eg := embedderPolicy(t, "embedder-egress")
	if m(eg, "spec", "endpointSelector", "matchLabels", "app") != "embedder" {
		t.Fatal("the egress policy does not select the embedder")
	}
	rules := m(eg, "spec", "egress").([]any)
	if len(rules) != 1 {
		t.Fatalf("%d egress rules: only DNS is allowed", len(rules))
	}
	if m(rules[0], "toEntities") != nil || m(rules[0], "toCIDR") != nil {
		t.Fatal("the egress reaches outside the cluster")
	}
	to := m(rules[0], "toEndpoints").([]any)
	if len(to) != 1 || m(to[0], "matchLabels", "k8s-app") != "kube-dns" {
		t.Fatalf("the egress is not to kube-dns: %v", to)
	}
	ports := m(rules[0], "toPorts").([]any)
	if len(ports) != 1 || m(ports[0], "ports").([]any)[0].(doc)["port"] != "53" {
		t.Fatalf("the egress is not only port 53: %v", ports)
	}
}

// The Service, the probes and the URL cac-service reads have to agree, or the
// pod runs and search never reaches it.
//
// Breakages it catches: another port in the Service, probes on paths the
// service does not serve, EMBEDDER_URL pointing elsewhere or removed.
func TestTheEmbedderServiceProbesAndBackendURLAgree(t *testing.T) {
	ds := docs(t, embedderManifest)
	svc := find(t, ds, "Service", "embedder")
	port := m(svc, "spec", "ports").([]any)[0].(doc)
	if asInt(port["port"]) != 8080 || asInt(port["targetPort"]) != 8080 || m(svc, "spec", "type") != "ClusterIP" {
		t.Fatalf("the Service is not ClusterIP embedder:8080: %v", svc["spec"])
	}
	c := m(find(t, ds, "Deployment", "embedder"), "spec", "template", "spec", "containers").([]any)[0]
	if m(c, "readinessProbe", "httpGet", "path") != "/readyz" || m(c, "livenessProbe", "httpGet", "path") != "/healthz" {
		t.Fatal("the probes are not /readyz (readiness) and /healthz (liveness)")
	}

	url := ""
	semanticEnv := ""
	for _, c := range m(find(t, docs(t, "2-deployment.yaml"), "Deployment", "cac-service"), "spec", "template", "spec", "containers").([]any) {
		envs, _ := m(c, "env").([]any)
		for _, e := range envs {
			if e.(doc)["name"] == "EMBEDDER_URL" {
				url, _ = e.(doc)["value"].(string)
			}
			if e.(doc)["name"] == "SEARCH_SEMANTIC" {
				semanticEnv, _ = e.(doc)["value"].(string)
			}
		}
	}
	if url != "http://embedder.cac.svc:8080" {
		t.Fatalf("cac-service EMBEDDER_URL is %q", url)
	}
	if strings.EqualFold(strings.TrimSpace(semanticEnv), "on") {
		t.Fatalf("cac-service SEARCH_SEMANTIC is %q: must stay off until searchexam -force-hybrid proves bge-m3", semanticEnv)
	}
}

// The model pin lives in three places (config.py, the Dockerfile ARGs and the
// workflow that downloads it for the tests) and the tests must run on the very
// model the image ships; the job must fail, not skip, without it; and the
// deploy must leave with the rollout's own exit code (4-nov-2026: a trailing
// `rm` turned a failed rollout green).
//
// Breakages it catches: a sha changed in one place only; EMBED_REQUIRE_MODEL
// removed; a command after `rollout status`.
func TestTheEmbedderWorkflowPinsTheModelAndExitsWithTheRollout(t *testing.T) {
	read := func(p string) string {
		b, err := os.ReadFile(p)
		if err != nil {
			t.Fatal(err)
		}
		return string(b)
	}
	wf := read("../../.github/workflows/embedder.yml")
	cfg := read("../../embedder/embedder/config.py")
	dockerfile := read("../../embedder/Dockerfile")
	for _, name := range []string{"MODEL_SHA256", "TOKENIZER_SHA256"} {
		get := func(text, pattern string) string {
			mm := regexp.MustCompile(pattern).FindStringSubmatch(text)
			if mm == nil {
				t.Fatalf("no %s in %s", name, pattern)
			}
			return mm[1]
		}
		fromWorkflow := get(wf, `(?m)^  `+name+`: ([0-9a-f]{64})$`)
		if got := get(cfg, `(?m)^`+name+` = "([0-9a-f]{64})"`); got != fromWorkflow {
			t.Errorf("%s: the workflow pins %s and config.py %s", name, fromWorkflow, got)
		}
		if got := get(dockerfile, `(?m)^ARG `+name+`=([0-9a-f]{64})$`); got != fromWorkflow {
			t.Errorf("%s: the workflow pins %s and the Dockerfile %s", name, fromWorkflow, got)
		}
	}
	if !strings.Contains(wf, `EMBED_REQUIRE_MODEL: "1"`) {
		t.Error("the test job does not set EMBED_REQUIRE_MODEL=1: a missing model would skip the tests")
	}

	d := docs(t, "../../.github/workflows/embedder.yml")[0]
	script, _ := m(d, "jobs", "deploy-gstd", "steps").([]any)[2].(doc)["run"].(string)
	lines := strings.Split(strings.TrimSpace(script), "\n")
	if last := lines[len(lines)-1]; !strings.HasPrefix(last, "kubectl -n cac rollout status deployment/embedder") || strings.Contains(last, "||") {
		t.Errorf("the deploy does not end with the rollout status: %q", last)
	}
}
