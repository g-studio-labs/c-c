# pgvector `bge-m3` 1024-dim migration (`command-and-control-687`)

Upgrades `search_embeddings.embedding` from `halfvec(384)` (`multilingual-e5-small`) to `halfvec(1024)` (`BAAI/bge-m3`) while keeping `SEARCH_SEMANTIC` off by default until `searchexam -force-hybrid` proves `bge-m3` improves retrieval on production misses.

- `apply.sql`: backs up existing `search_embeddings` rows into `dwit_backup.search_embeddings_20261219` in the same transaction, clears incompatible 384-dim rows, alters `embedding` to `halfvec(1024)`, and recreates `idx_search_embeddings_hnsw`. Idempotent when run twice.
- `verify.sql`: checks column type (`halfvec(1024)`), HNSW index definition, backup row count, and that `cac_user` can compute cosine distance and create a 1024-dim HNSW index.
- `restore.sql`: reverts `embedding` back to `halfvec(384)`, restores rows from `dwit_backup.search_embeddings_20261219`, and recreates `idx_search_embeddings_hnsw`. Run with `SEARCH_SEMANTIC=off` or after rolling back `cac-service` and `embedder` to `e5-small`.

```sh
ssh gstd 'kubectl -n data exec -i postgres-1 -c postgres -- psql -U postgres -d cac -v ON_ERROR_STOP=1' < apply.sql
ssh gstd 'kubectl -n data exec -i postgres-1 -c postgres -- psql -U postgres -d cac -v ON_ERROR_STOP=1' < apply.sql
ssh gstd 'kubectl -n data exec -i postgres-1 -c postgres -- psql -U postgres -d cac -tA' < verify.sql
```
