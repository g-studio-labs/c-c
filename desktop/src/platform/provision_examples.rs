//! Lo que la guía de Aprovisionar enseña junto a cada pantalla: los mismos
//! métodos que pintan la pantalla, con datos inventados.

use cac_core::ProvisioningRequest;
use serde_json::json;

use super::*;

pub(super) fn guide_with_examples(cx: &mut Context<ProvisionView>) -> Entity<PageGuide> {
    let view = cx.weak_entity();
    cx.new(|cx| {
        PageGuide::new("provision", super::super::provision_guide::SCREENS, super::super::provision_guide::STEPS, cx)
            .with_example(std::rc::Rc::new(move |n, window, cx| view.update(cx, |view, cx| view.example(n, window, cx)).ok().flatten()))
    })
}

/// Un dato de ejemplo desde JSON; el escritorio no depende de `serde` para
/// poder escribir esto como función genérica.
macro_rules! sample {
    ($($json:tt)*) => {
        serde_json::from_value(json!($($json)*)).unwrap_or_default()
    };
}

impl ProvisionView {
    fn example(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = Backend::snapshot(cx).read(cx).platform.clone();
        let mut server = state.open_server.as_ref().and_then(|id| state.servers.iter().find(|server| &server.id == id)).cloned()?;
        let mut provision = state.provision.clone().filter(|p| p.server_id == server.id)?;
        server.name = "demo-vps".into();
        let version = json!({ "seq": 2, "hash": "example", "playbooks": [
            { "id": "base", "name": "Base", "risk": "change" },
            { "id": "swarm", "name": "Swarm", "risk": "change" },
        ]});
        let package: ProvisioningPackage = sample!({ "id": "infra", "name": "infra", "current": version, "versions": [version] });
        provision.effective = serde_json::from_value(json!({ "serverId": server.id, "configSeq": 4, "package": { "id": "infra", "name": "infra", "seq": 2, "hash": "example" } })).ok();
        provision.package = Some(package.clone());
        provision.playbook_id = "base".into();
        provision.permissions.edit_config = true;
        provision.permissions.run = true;
        provision.permissions.decide = true;
        let now = chrono::Utc::now().to_rfc3339();
        match n {
            0 => {
                let run: ProvisionRun = sample!({ "id": "example", "playbook": "base", "target": "demo-vps", "status": "succeeded", "startedByName": "Ana", "startedAt": now, "summary": "demo-vps : ok=12 changed=2 failed=0" });
                Some(div().rounded(px(8.)).border_1().border_color(cx.theme().border).leading_sm().child(self.history_row(&run, cx)).into_any_element())
            }
            1 => {
                let chosen = (self.chosen_package.take(), self.chosen_seq.take());
                let choice = self.package_choice(&server, &provision, std::slice::from_ref(&package), false, cx);
                (self.chosen_package, self.chosen_seq) = chosen;
                let playbooks = provision.package_playbooks();
                let chips = playbook_chips(playbooks, playbooks.first(), cx);
                Some(div().flex().flex_col().gap_3().child(choice).child(chips).into_any_element())
            }
            2 => {
                let mut running = state.clone();
                running.provision_output = Some(Default::default());
                if let Some(output) = running.provision_output.as_mut() {
                    output.server_id = server.id.clone();
                    output.lines = ["TASK [firewall]", "changed: [demo-vps]", "PLAY RECAP", "demo-vps : ok=12 changed=2 failed=0"].map(|line| cac_core::LogLine { spans: cac_core::ansi_spans(line) }).to_vec();
                }
                let button = rehearse_button(tr(cx, "common:provision.rehearse"));
                let output = self.output(&server, &running, &self.example_logs, cx);
                Some(div().flex().flex_col().gap_3().child(button).child(output).into_any_element())
            }
            _ => {
                let failed = n == 4;
                let failures = if failed { json!([{ "host": "demo-vps", "task": "docker", "message": tr(cx, "common:guide.sampleFailure") }]) } else { json!([]) };
                let request: ProvisioningRequest = sample!({
                    "id": "example", "serverId": server.id, "playbook": "base", "project": "infra", "risk": "change", "configSeq": 4,
                    "requestedByName": "Ana", "source": "app", "status": if failed { "failed" } else { "awaiting_approval" }, "createdAt": now,
                    "check": { "hosts": ["demo-vps"], "ok": 12, "changed": if failed { 0 } else { 2 }, "changedTasks": if failed { json!([]) } else { json!(["firewall", "docker"]) }, "failures": failures },
                });
                let panel = self.requests.clone()?;
                Some(panel.update(cx, |panel, cx| panel.row(&request, &provision, &server, None, window, cx)))
            }
        }
    }
}
