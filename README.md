# cashu-mint-audit

A tiny, standalone async Rust client for the **Cashu mint auditor** — calle's
[round-robin auditor](https://audit.8333.space) that perpetually sends Lightning
payments in a circle between Cashu mints and records which ones pay and which
fail.

This crate wraps the auditor's public JSON API (`https://api.audit.8333.space`)
and derives a per-mint **health** summary (success rate, last-seen-good, recent
failures) from the raw swap history — so a wallet can show honest reliability
signal next to a mint before a user trusts it with ecash.

No wallet, Nostr, or protocol dependencies — releasable and consumable on its own.

## Usage

```rust
use cashu_mint_audit::{AuditorClient, HealthRating};

#[tokio::main]
async fn main() -> Result<(), cashu_mint_audit::AuditError> {
    let client = AuditorClient::new();

    // Every mint the auditor tracks, with its NUT-06 info.
    let mints = client.list_mints().await?;

    for m in mints.iter().take(5) {
        let health = client.health_for(m.id, 100).await?;
        let badge = match health.rating() {
            HealthRating::Healthy    => "🟢 healthy",
            HealthRating::Degraded   => "🟡 degraded",
            HealthRating::Unreliable => "🔴 unreliable",
            HealthRating::Unknown    => "⚪ unknown",
        };
        println!(
            "{:<40} {badge}  {:.0}% of {} swaps ok",
            m.name().unwrap_or_else(|| m.url.clone()),
            health.success_rate * 100.0,
            health.sampled_swaps,
        );
    }
    Ok(())
}
```

Look a mint up by URL and get its health directly:

```rust
let health = client.health_for_url("https://mint.minibits.cash/Bitcoin", 100).await?;
```

## API surface

| Method | Endpoint | Returns |
|--------|----------|---------|
| `list_mints()` | `GET /mints/` | `Vec<AuditedMint>` (with NUT-06 info) |
| `mint_by_url(url)` | `GET /mints/url?url=` | `AuditedMint` |
| `mint(id)` | `GET /mints/{id}` | `AuditedMint` |
| `swaps(id, query)` | `GET /swaps/mint/{id}` | `Vec<Swap>` |
| `stats()` | `GET /stats/` | `AuditorStats` |
| `health_for(id, sample)` | derived | `MintHealth` |
| `health_for_url(url, sample)` | derived | `MintHealth` |

`MintHealth::from_swaps` is pure and unit-testable without a network.

## Development

Build and run all Rust tests with Bazel:

```sh
tools/bazelw test //...
```

Run the live-network example explicitly with:

```sh
tools/bazelw run //:explore
```

## Caveats

- The auditor is a **best-effort community service**, not ground truth. Health
  reflects the auditor's own round-robin payments, not a mint's full behaviour.
- `Unknown` (fewer than 3 sampled swaps) means "no signal", not "bad".
- Point at your own deployment with `AuditorClient::with_base_url(...)`.

## Features

- `rustls` (default) — TLS via rustls.
- `native-tls` — use the platform's native TLS instead.

## License

MIT
