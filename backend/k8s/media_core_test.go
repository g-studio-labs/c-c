package k8s_test

import (
	"bytes"
	"errors"
	"io"
	"os"
	"strings"
	"testing"

	"gopkg.in/yaml.v3"
)

const mediaCoreTemplate = "../../infra/ansible/roles/media_core/templates/media-core.yaml.j2"

func renderMediaCoreManifest(t *testing.T) []doc {
	t.Helper()
	b, err := os.ReadFile(mediaCoreTemplate)
	if err != nil {
		t.Fatal(err)
	}
	rendered := strings.NewReplacer(
		"{{ ansible_managed }}", "ansible",
		"{{ media_core_namespace }}", "media",
		"{{ media_core_image }}", "ghcr.io/g-studio-labs/media-core:0.2.0",
		"{{ media_core_replicas }}", "1",
		"{{ media_core_concurrency }}", "2",
		"{{ media_core_cpu_request }}", "100m",
		"{{ media_core_cpu_limit }}", "2",
		"{{ media_core_memory_request }}", "256Mi",
		"{{ media_core_memory_limit }}", "1Gi",
		"{{ media_core_ephemeral_request }}", "256Mi",
		"{{ media_core_tmp_size_limit }}", "1200Mi",
		"{% for client in media_core_allowed_clients %}\n", "",
		"{% endfor %}\n", "",
		"{{ client.namespace }}", "cac",
		"{{ client.app }}", "cac-service",
	).Replace(string(b))

	dec := yaml.NewDecoder(bytes.NewReader([]byte(rendered)))
	var out []doc
	for {
		var d doc
		if err := dec.Decode(&d); errors.Is(err, io.EOF) {
			break
		} else if err != nil {
			t.Fatalf("%s: %v", mediaCoreTemplate, err)
		}
		if d != nil {
			out = append(out, d)
		}
	}
	return out
}

// media-core must stay below cac-production priority and ask for ephemeral storage
// without setting an ephemeral-storage limit (gstd disk-pressure guards), while
// running as non-root 65532 with a read-only root filesystem and ClusterIP only.
func TestMediaCoreManifestRespectsDiskPressureAndSecurityGuards(t *testing.T) {
	ds := renderMediaCoreManifest(t)
	dep := find(t, ds, "Deployment", "media-core")
	podSpec := m(dep, "spec", "template", "spec")
	if got := m(podSpec, "priorityClassName"); got != nil {
		t.Fatalf("media-core sets priorityClassName %v: it must stay below cac-production", got)
	}
	if m(podSpec, "securityContext", "runAsNonRoot") != true || asInt(m(podSpec, "securityContext", "runAsUser")) != 65532 {
		t.Fatalf("media-core must run as non-root UID 65532, got %v", m(podSpec, "securityContext"))
	}
	c := m(podSpec, "containers").([]any)[0].(doc)
	if m(c, "securityContext", "readOnlyRootFilesystem") != true || m(c, "securityContext", "allowPrivilegeEscalation") != false {
		t.Fatalf("media-core container securityContext is too permissive: %v", c["securityContext"])
	}
	res := m(c, "resources")
	if m(res, "requests", "ephemeral-storage") == nil {
		t.Fatal("media-core does not request ephemeral-storage")
	}
	if m(res, "limits", "ephemeral-storage") != nil {
		t.Fatal("media-core caps ephemeral-storage: going over would trigger eviction")
	}
	if m(res, "limits", "cpu") == nil || m(res, "limits", "memory") == nil {
		t.Fatal("media-core must bound cpu and memory limits")
	}
	vols := m(podSpec, "volumes").([]any)
	if m(vols[0], "emptyDir", "sizeLimit") == nil {
		t.Fatal("media-core /tmp emptyDir must set sizeLimit")
	}
	svc := find(t, ds, "Service", "media-core")
	if m(svc, "spec", "type") != "ClusterIP" {
		t.Fatalf("media-core service must be ClusterIP, got %v", m(svc, "spec", "type"))
	}
}

// media-core's CiliumNetworkPolicy must select media-core (never cac-service),
// allow cac-service from namespace cac and host probes, and cac-service must
// point MEDIA_CORE_URL at the internal ClusterIP service.
func TestMediaCoreNetworkPolicyAndBackendURLAgree(t *testing.T) {
	ds := renderMediaCoreManifest(t)
	ing := find(t, ds, "CiliumNetworkPolicy", "media-core-ingress")
	if m(ing, "spec", "endpointSelector", "matchLabels", "app") != "media-core" {
		t.Fatal("media-core-ingress must select app: media-core")
	}
	rules := m(ing, "spec", "ingress").([]any)
	from := m(rules[0], "fromEndpoints").([]any)[0]
	if m(from, "matchLabels", "k8s:io.kubernetes.pod.namespace") != "cac" || m(from, "matchLabels", "app") != "cac-service" {
		t.Fatalf("media-core-ingress must allow cac-service in namespace cac, got %v", from)
	}
	ents := m(rules[1], "fromEntities").([]any)
	if len(ents) != 1 || ents[0] != "host" {
		t.Fatalf("media-core-ingress must allow host probes, got %v", ents)
	}

	mediaCoreURL := ""
	for _, c := range m(find(t, docs(t, "2-deployment.yaml"), "Deployment", "cac-service"), "spec", "template", "spec", "containers").([]any) {
		envs, _ := m(c, "env").([]any)
		for _, e := range envs {
			if e.(doc)["name"] == "MEDIA_CORE_URL" {
				mediaCoreURL, _ = e.(doc)["value"].(string)
			}
		}
	}
	if mediaCoreURL != "http://media-core.media.svc:8080" {
		t.Fatalf("cac-service MEDIA_CORE_URL = %q, want http://media-core.media.svc:8080", mediaCoreURL)
	}
}
