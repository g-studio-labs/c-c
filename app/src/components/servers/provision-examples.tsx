// Lo que la guía enseña en cada pantalla: los componentes de la pantalla con
// datos inventados. Nada de aquí habla con cac.
import { Play } from "lucide-react";
import type { ReactNode } from "react";
import { useT } from "@/lib/i18n";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import PackageSource from "@/components/servers/PackageSource";
import { RequestRow } from "@/components/servers/ProvisioningRequests";
import { HistoryRow, PlaybookPicker, RunOutput } from "@/components/servers/provision-pieces";
import type { ProvisioningRequest } from "@/types/server-config";
import type { PackageVersion } from "@/types/provisioning-package";

const server = { id: "example", orgId: "example", name: "demo-vps" };
const playbooks: PackageVersion["playbooks"] = [
  { id: "base", name: "Base", file: "base.yml", risk: "change" },
  { id: "swarm", name: "Swarm", file: "swarm.yml", risk: "change" },
];
const versions: PackageVersion[] = [{ seq: 2, hash: "example", playbooks }];
const packages = [{ id: "infra", name: "infra", current: versions[0] }];
const nothing = () => {};

const request = (over: Partial<ProvisioningRequest>): ProvisioningRequest => ({
  id: "example", serverId: server.id, playbook: "base", project: "infra", risk: "change", configSeq: 4, reason: "",
  requestedBy: "example", requestedByName: "Ana", source: "app", status: "awaiting_approval", flags: [], autoApproved: false, createdAt: new Date().toISOString(),
  check: { hosts: ["demo-vps"], ok: 12, changed: 2, unreachable: 0, failed: 0, changedTasks: ["firewall", "docker"], paths: [], diff: "", exitCode: 0, failures: [], logTail: "" },
  ...over,
});

function Example({ id }: { id: string }) {
  const { t } = useT();
  if (id === "what") {
    return (
      <ul className="rounded-md border">
        <HistoryRow
          run={{ id: "example", serverId: server.id, kind: "playbook", project: "infra", playbook: "base", target: "demo-vps", varNames: "", startedBy: "example", startedByName: "Ana", startedAt: new Date(Date.now() - 3_600_000).toISOString(), status: "succeeded", summary: "demo-vps : ok=12 changed=2 failed=0", logTail: "" }}
        />
      </ul>
    );
  }
  if (id === "choose") {
    return (
      <Card>
        <CardContent className="space-y-3">
          <PackageSource server={server} pinned={{ id: "infra", name: "infra", seq: 2, hash: "example" }} canEdit busy={false} onChanged={nothing} example={{ packages, versions }} />
          <PlaybookPicker playbooks={playbooks} chosen={playbooks[0]} onChange={nothing} />
        </CardContent>
      </Card>
    );
  }
  if (id === "rehearse") {
    return (
      <>
        <Button className="w-full">
          <Play className="mr-1 size-4" />
          {t("common:provision.rehearse")}
        </Button>
        <RunOutput lines={["TASK [firewall]", "changed: [demo-vps]", "PLAY RECAP", "demo-vps : ok=12 changed=2 failed=0"]} className="min-h-0" />
      </>
    );
  }
  if (id === "failure") {
    const check = request({}).check!;
    return (
      <RequestRow
        req={request({ status: "failed", check: { ...check, changed: 0, failed: 1, changedTasks: [], failures: [{ host: "demo-vps", task: "docker", message: t("common:guide.sampleFailure") }] } })}
        server={server}
        canDecide={false}
        onChanged={nothing}
      />
    );
  }
  return <RequestRow req={request({})} server={server} canDecide onChanged={nothing} />;
}

export function provisionExample(id: string): ReactNode {
  return id === "phone" ? undefined : <Example id={id} />;
}
