// SPDX-License-Identifier: MPL-2.0
//
// Prints seven days of made-up Usage Export lines (one per account per hour)
// in the format Ledger writes, for trying the Obsidian charts in
// docs/obsidian.md. Usage: bun scripts/demo-usage-log.ts > ai-usage.jsonl

const HOUR = 3_600_000;
const now = Math.floor(Date.now() / HOUR) * HOUR;
const start = now - 7 * 24 * HOUR;

const accounts = [
  { provider: "claude", account: "3f9a1c0b2d4e", labels: ["Session", "Weekly"], perHour: 9_000 },
  { provider: "codex", account: "b71e0d9a44c2", labels: ["5h", "Weekly"], perHour: 6_000 },
];

for (let t = start; t <= now; t += HOUR) {
  const hour = new Date(t).getUTCHours();
  const working = hour >= 14 && hour <= 23;
  const dayStart = t - (t % (24 * HOUR));
  const hoursIntoDay = (t - dayStart) / HOUR;
  for (const [index, a] of accounts.entries()) {
    const session = working ? Math.min(100, ((hour - 14) % 5) * 18 + index * 7 + 6) : 0;
    const weekly = Math.min(100, ((t - start) / (7 * 24 * HOUR)) * 70 + index * 5);
    // Busier and quieter days, so the daily bars differ.
    const dayFactor = 0.5 + ((Math.floor(dayStart / (24 * HOUR)) * 7 + index * 3) % 10) / 10;
    const tokens = Math.round(Math.max(0, hoursIntoDay - 13) * a.perHour * (1 + index * 0.3) * dayFactor);
    const line = {
      ts: new Date(t + 5 * 60_000).toISOString(),
      provider: a.provider,
      account: a.account,
      windows: [
        { label: a.labels[0], used_percent: session, reset_at: null },
        { label: a.labels[1], used_percent: Math.round(weekly * 10) / 10, reset_at: null },
      ],
      cost: null,
      tokens_today: tokens,
      credits: null,
    };
    console.log(JSON.stringify(line));
  }
}
