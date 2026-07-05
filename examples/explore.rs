//! Live smoke: list the auditor's mints and print each one's health.
//! `cargo run --example explore` (hits the real network).

#[tokio::main]
async fn main() -> Result<(), cashu_mint_audit::AuditError> {
    use cashu_mint_audit::{AuditorClient, HealthRating};

    let client = AuditorClient::new();
    let stats = client.stats().await?;
    println!(
        "auditor: {} mints tracked · {} total swaps · {} in last 24h\n",
        "?", stats.total_swaps, stats.total_swaps_24h
    );

    let mut mints = client.list_mints().await?;
    mints.sort_by_key(|m| m.id);

    for m in mints.iter().take(12) {
        let health = client.health_for(m.id, 60).await?;
        let badge = match health.rating() {
            HealthRating::Healthy => "🟢",
            HealthRating::Degraded => "🟡",
            HealthRating::Unreliable => "🔴",
            HealthRating::Unknown => "⚪",
        };
        println!(
            "{badge} {:<42} {:>3.0}% ok  ({}/{} swaps)  last-ok {}",
            m.name().unwrap_or_else(|| m.url.clone()),
            health.success_rate * 100.0,
            health.ok,
            health.sampled_swaps,
            health.last_ok_at.as_deref().unwrap_or("—"),
        );
    }
    Ok(())
}
