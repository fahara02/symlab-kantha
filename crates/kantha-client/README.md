# kantha-client

The `Diarizer` trait and a supervised Kantha sidecar behind it: spawned, health-checked,
restarted with backoff, with a bounded queue and a deadline on every call. A caller never blocks
past its budget and always gets a typed answer, `Unavailable` included. See the repository's
`DESIGN.md` and `docs/shruti-integration.md`.
