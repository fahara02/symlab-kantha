# kantha-proto

The binary protocol between a Kantha hub and its sidecar over the sidecar's stdin and stdout:
a 16-byte header (magic, version, kind, body length, FNV-1a checksum) and a body. See
`docs/protocol.md` in the repository.
