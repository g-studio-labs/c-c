package handler

import "sync"

// Al apagar el pod, las conexiones largas (el stream SSE de eventos y el
// long-poll del agente) no terminan solas: `http.Server.Shutdown` espera a que
// cada handler vuelva, y un handler de SSE sólo vuelve cuando el cliente
// cuelga. Cada pod viejo de un rolling update se quedaba, pues, hasta el
// plazo de Shutdown (30 s) sumado a los 15 s del preStop, y con dos réplicas
// y maxSurge 1 el `rollout status` de deploy.sh pasaba de sus 3 minutos
// aunque el despliegue saliera bien (command-and-control-579).
//
// StartDraining avisa a esos handlers de que se acabó: vuelven, el cliente
// reconecta (EventSource lo hace solo, con Last-Event-ID) y llega a otro pod.
var (
	drain     = make(chan struct{})
	drainOnce sync.Once
)

// StartDraining cierra los streams largos. Se llama al recibir SIGTERM, antes
// de http.Server.Shutdown. Idempotente.
func StartDraining() { drainOnce.Do(func() { close(drain) }) }
