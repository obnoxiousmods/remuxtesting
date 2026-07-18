# Index review

Indexes are derived from query predicates and ordering, not copied mechanically across engines.

1. Point lookup uses each engine's primary index.
2. Browse puts equality keys before the available-date ordering key and stable id tiebreaker.
3. Prefix search materializes or indexes the same case-folded expression used by the query.
4. Tag lookup starts with tag for relational engines; Arango embeds tags and MongoDB uses a
   multikey compound index.
5. Relations support both outbound and inbound lookup. The measured hot role is `actor`, which is
   present in production data; Arango adds vertex-centric composites.
6. Hierarchy starts with parent id, then kind/order fields.
7. Continue-watching starts with user and supports last-played order while covering state columns
   where the engine supports it.
8. History starts with user/event and descending creation time; media/time supports reverse lookup.
9. Popularity starts with period identity and latest before descending score.
10. Write indexes are limited to read-critical shapes because every extra index increases write and
    storage cost.

The harness captures `EXPLAIN` output for every workload and record scale. A schema is not accepted
just because an index exists; the recorded plan must show the optimizer selecting a sensible path.
At very large history volumes, PostgreSQL time partitioning and/or BRIN may help retention and range
scans, but partitioning is intentionally not enabled at small scales where it adds planning cost.
