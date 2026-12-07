//! Las tres tarjetas de arriba de la lista de servidores (`Dashboard.tsx`):
//! cuántos hay, cuántos agentes contestan y de cuántas clases son.

use crate::platform::{Server, ServerHealth, ServerKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServerSummary {
    pub total: usize,
    /// Los swarm cuyo agente contesta.
    pub online: usize,
    /// Los swarm, que son los únicos con agente: el denominador de `online`.
    pub with_agent: usize,
    /// Cuántas clases distintas de clúster hay.
    pub kinds: usize,
}

pub fn server_summary(servers: &[Server]) -> ServerSummary {
    let mut kinds: Vec<ServerKind> = Vec::new();
    for server in servers {
        if !kinds.contains(&server.kind) {
            kinds.push(server.kind);
        }
    }
    let swarm = || servers.iter().filter(|server| server.kind == ServerKind::DockerSwarm);
    ServerSummary { total: servers.len(), online: swarm().filter(|server| server.status == ServerHealth::Online).count(), with_agent: swarm().count(), kinds: kinds.len() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(kind: ServerKind, status: ServerHealth) -> Server {
        Server { kind, status, ..Server::default() }
    }

    /// Roturas que atrapa: contar como agente a un clúster de kubernetes (que
    /// no lleva el agente de swarm), contar una clase dos veces, o dar por en
    /// línea a uno que no contesta.
    #[test]
    fn only_swarm_servers_count_as_agents_and_each_kind_counts_once() {
        let servers = [
            server(ServerKind::DockerSwarm, ServerHealth::Online),
            server(ServerKind::DockerSwarm, ServerHealth::Offline),
            server(ServerKind::DockerSwarm, ServerHealth::Pending),
            server(ServerKind::Kubernetes, ServerHealth::Online),
        ];
        assert_eq!(server_summary(&servers), ServerSummary { total: 4, online: 1, with_agent: 3, kinds: 2 });
        assert_eq!(server_summary(&[]), ServerSummary::default());
    }
}
