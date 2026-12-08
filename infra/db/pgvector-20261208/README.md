# pgvector en la base `cac` (command-and-control-689)

Instala la extensión `vector` (pgvector 0.8.7, ya en la imagen CNPG `18.6-standard`). `cac_user` no es superusuario y la
extensión no es `trusted`, así que va como `postgres`.

- `apply.sql`: guarda `pg_extension` en `ops_backup.pg_extension_20261208` y crea la extensión. Idempotente.
- `verify.sql`: versión, respaldo, y que `cac_user` puede usar `halfvec` y crear un HNSW.
- `restore.sql`: borra `search_embeddings` (derivada, se regenera) y la extensión. Antes, `SEARCH_SEMANTIC=off`.

```
ssh gstd 'kubectl -n data exec -i postgres-1 -c postgres -- psql -U postgres -d cac' < apply.sql   # dos veces
ssh gstd 'kubectl -n data exec -i postgres-1 -c postgres -- psql -U postgres -d cac -tA' < verify.sql
```
