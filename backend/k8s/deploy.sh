#!/usr/bin/env bash
# Despliega cac en el clúster donde corre (gstd), desde el runner `gstd`: los
# manifiestos de backend/k8s en $NS y un rollout que tiene que terminar.
#
# Sin secretos: no los lee ni los escribe. Los pone el playbook `cac-secrets`
# de infra/ansible desde 1Password (ítem «cac prod»), pedido y aprobado en cac
# como cualquier cambio del servidor; GitHub y el runner no ven ninguno. Aquí
# sólo se comprueba que estén, para que un clúster sin ellos falle diciendo por
# qué en vez de dejar pods en CreateContainerConfigError.
#
# Tampoco el namespace, los permisos del runner, los de clúster de cac-hub
# (0-rbac-cluster.yaml) ni la prioridad de producción (0-priority-cluster.yaml,
# que cac-service pide y sin la que su pod no se crea): ésos los pone un admin,
# porque son de clúster y el runner no puede darse permisos a sí mismo.
set -euo pipefail

NS="${NS:-cac}"
DIR="$(cd "$(dirname "$0")" && pwd)"

# No se consulta el namespace: es de clúster y el runner sólo
# tiene el Role de $NS (gstd, 4-nov-2026: «forbidden»). Si $NS no existe, la
# consulta de los Secrets ya falla.
if ! kubectl -n "$NS" get secret cac-secret cac-valkey livekit-secret recordings-mux-secret livekit-egress-secret -o name >/dev/null; then
  echo "faltan los Secrets de cac en $NS: pide el playbook cac-secrets en cac (Servidores → Provisioning)" >&2
  exit 1
fi

# Los manifiestos, sin 1-secrets.yaml (es un ejemplo vacío) ni los de
# clúster (0-rbac-cluster.yaml, 0-priority-cluster.yaml: los aplica un admin).
for f in 0-rbac.yaml 2-deployment.yaml 3-service.yaml 4-http-route.yaml \
         5-livekit.yaml 6-livekit-route.yaml 7-livekit-egress.yaml; do
  kubectl apply --server-side --force-conflicts -n "$NS" -f "$DIR/$f"
done

# `:latest` no cambia de etiqueta: sin el restart el pod seguiría con la imagen
# vieja y los Secrets de antes. Y el rollout tiene que terminar: un pod nuevo
# que no arranca es un despliegue fallido, aunque los viejos sigan sirviendo.
kubectl -n "$NS" rollout restart deployment/cac-service

# El plazo sale de la cuenta, no del ojo (command-and-control-579). Con 2
# réplicas, maxSurge 1 y maxUnavailable 0 el rollout son dos pasos seguidos, y
# cada uno espera a que el pod nuevo esté listo (arranca en ~3 s, sonda cada
# 5 s) Y a que el viejo termine: preStop 15 s + apagado ordenado, y nunca más
# que terminationGracePeriodSeconds (50 s). Antes los streams SSE no se cerraban
# al apagar, así que cada viejo agotaba esos 45–50 s y dos pasos más la
# programación pasaban de 180 s (28-nov, a8600e51: «timed out», con las dos
# réplicas nuevas ya 1/1). Ahora el viejo sale en ~16 s (StartDraining).
# Peor caso aun sin eso: 2 × (50 s de gracia + 45 s de programar y bajar la
# imagen) = 190 s; 240 s lo cubre con margen y un pod que de verdad no
# arranca sigue fallando en cuatro minutos, no en diez.
#
# Si vence, se deja a la vista dónde se fueron los minutos: es lo que faltaba
# para medirlo en vez de suponerlo.
if ! kubectl -n "$NS" rollout status deployment/cac-service --timeout=240s; then
  echo "--- el rollout no terminó en 240 s: estado, para saber dónde se fue el tiempo ---" >&2
  kubectl -n "$NS" get pods -l app=cac-service -o wide >&2 || true
  kubectl -n "$NS" get events --sort-by=.lastTimestamp 2>&1 | tail -25 >&2 || true
  exit 1
fi
