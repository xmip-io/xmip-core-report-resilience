# xmip-core-report-resilience

The Resilience Report: every single point of failure a cluster's
`cluster.xmip` gives, each standby's lag behind its primary, and what a
failover would lose (ADR-0072, amendments 2026-11-12 and 2026-12-09). A
technology of [xmip-core-report](https://github.com/xmip-io/xmip-core-report),
whose shared opening it answers through: a `report::whole::Whole`, the
`Probe` of a Quest taking no parameter, opened on a cluster's file read
whole and answering one `report::Sheet` of findings.

A row per role, one for Xmip Storage, one for its standbys' lag and one per
piece of work — a Receive Location, a Send Port, a Work Process — with the
nodes it is on. A part only one node stands for, or none, is a gap with the
setting that closes it. A single embedded store owns its data locally.
For a witnessed pair the report names its configured witness, the set and
the requirement for two durable copies. If a grant expires, only a new
grant can authorize writes. Storage endpoints are not database replicas.
Database providers manage their own failover policies. The lag row shows
where every surface shows each standby's lag; a Send Port naming no second
Send Location to fail over to says the Message fails once its retries are
spent. What it presents is `configure::redundancy`'s one reading of the
file; this module holds the rows and their words alone.

```rust
use report::Probe;

let answer = report_resilience::REPORT.open(&installation, None, Some("Xmip Storage"))?;
```

xmip-core-operate, the library every surface loads, lists it by `NAME`
and `COVERS` among Xmip's own and carries it into the runtime's list,
which opens it through `xmip_operate.h` section 25 on
every surface: `xmip report Resilience`, `Get-XmipReport -Name
Resilience` and the GUI's Reports view.

## Verification

`cargo test -p xmip-core-report-resilience`: the Reference Environment's
parts and single points, a part one node stands for, and the answer opened
on the test cluster and refused on a node's own configuration.
