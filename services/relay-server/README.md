# RustWord relay server

The relay accepts WebSocket room connections at `/ws/{room_id}`. Keep its listener private and place Caddy in front for TLS. LAN sharing continues to use direct TCP and does not depend on this service.

## Run locally

```powershell
cargo run -p rustword-relay
```

The default listener is `127.0.0.1:47832`. Set `RUSTWORD_RELAY_BIND` to change it. `GET /health` returns service status and the in-memory room count.

## Deploy behind Caddy on Linux

1. Build on the VPS: `cargo build --release -p rustword-relay`.
2. Install the binary and the example systemd unit. Run it as a dedicated unprivileged user with `RUSTWORD_RELAY_BIND=127.0.0.1:47832`.
3. Copy `Caddyfile.example`, replace `relay.example.com` with your domain, and run Caddy. Caddy provisions TLS and proxies WebSocket upgrades.
4. Set `RUSTWORD_RELAY_URL=wss://relay.example.com` in RustWord, or enter that URL in Collaborate > Browser / relay.
5. Check `https://relay.example.com/health`, then test with two computers on different networks.

The invitation is a bearer credential: it contains an unpredictable room ID and a 256-bit token. The relay hashes the token for authorization. Each room allows two clients. Messages are limited to 8 MiB, pending messages per client are bounded, and each source IP is limited to 60 connection attempts per minute. When a client cannot keep up, it is disconnected and can rejoin to get the latest document snapshot. Empty rooms expire after six hours. The service stores the latest document in memory only and does not persist document content.

When Caddy connects over loopback, the relay uses the last address in `X-Forwarded-For` for rate limiting and connection logs. Keep the relay bound to loopback so remote clients cannot spoof that header. The service writes startup and peer join/leave events to stderr; systemd captures them in the journal. Add host-level alerting/monitoring before relying on the service in production.

The relay does not replace LAN sharing. Remote invitations use WSS through the configured relay URL; normal LAN host and join continue working offline.
