# Charting Ledger usage in Obsidian

Ledger's **Usage Export** (README, [Usage history and Obsidian](../README.md#usage-history-and-obsidian)) appends one JSON line per account per hour. With the export path inside an Obsidian vault, a note can chart it with two community plugins:

- [Dataview](https://github.com/blacksmithgu/obsidian-dataview), with **Enable JavaScript Queries** turned on in its settings.

- [Charts](https://github.com/phibr0/obsidian-charts), which provides `window.renderChart`.

<img src="obsidian-usage.png" alt="An Obsidian note charting a week of demo usage: limit used per hour and tokens per day" width="640">

## Setup

1. Point the export at a file inside the vault, for example `<vault>/_data/ai-usage.jsonl` (create the `_data` folder first).

2. Turn on **Usage Export** in Ledger's settings, under OPTIONAL.

3. Paste the block below into any note, such as a dashboard, and set `LOG` to the file's path relative to the vault root.

The first lines appear after the next refresh; the charts fill in hour by hour.

Point each computer at its own file. Two machines appending to one synced file (Obsidian Sync, Syncthing, Dropbox) produce sync conflicts and lost lines, so give each computer its own file name, such as `ai-usage-laptop.jsonl`. Obsidian Sync also skips `.jsonl` files unless syncing other file types is turned on in its settings.

## The block

````markdown
```dataviewjs
const LOG = "_data/ai-usage.jsonl";   // path inside the vault
const DAYS = 7;

let text = "";
try { text = await app.vault.adapter.read(LOG); } catch (e) {}
const since = Date.now() - DAYS * 86400000;
const rows = text.split("\n").flatMap((line) => {
    try {
        const row = JSON.parse(line);
        return Date.parse(row.ts) >= since ? [row] : [];
    } catch (e) { return []; }
});

if (rows.length === 0) {
    dv.paragraph(`No Ledger usage in the last ${DAYS} days at ${LOG} yet.`);
} else {
    // Several accounts on one provider get a short suffix from the opaque id.
    const accounts = {};
    for (const row of rows) (accounts[row.provider] ??= new Set()).add(row.account);
    const name = (row) => accounts[row.provider].size > 1
        ? `${row.provider} ${row.account.slice(0, 4)}`
        : row.provider;
    // Each series gets its own color, readable on dark and light themes.
    const COLORS = ["#60a5fa", "#f59e0b", "#34d399", "#f472b6", "#a78bfa", "#f87171", "#2dd4bf", "#facc15"];
    const color = (i) => COLORS[i % COLORS.length];
    // "YYYY-MM-DDTHH" in this computer's local time.
    const pad = (n) => String(n).padStart(2, "0");
    const localHour = (ts) => {
        const d = new Date(ts);
        return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}`;
    };

    // Chart 1: the first limit window (the one the panel shows), hour by hour.
    const hours = [...new Set(rows.map((r) => localHour(r.ts)))].sort();
    const limits = {};
    for (const row of rows) {
        const window = row.windows[0];
        if (!window) continue;
        const key = `${name(row)} · ${window.label}`;
        (limits[key] ??= {})[localHour(row.ts)] = window.used_percent;
    }
    dv.header(4, "Limit used (%)");
    window.renderChart({
        type: "line",
        data: {
            labels: hours.map((h) => `${h.slice(5, 10)} ${h.slice(11)}:00`),
            datasets: Object.entries(limits).map(([label, byHour], i) => ({
                label,
                data: hours.map((h) => byHour[h] ?? null),
                borderColor: color(i),
                backgroundColor: color(i),
                spanGaps: true,
                pointRadius: 0,
                tension: 0.2,
            })),
        },
        options: { scales: { y: { min: 0, max: 100 } } },
    }, dv.container);

    // Chart 2: tokens per day, the day's highest tokens_today per account.
    const days = [...new Set(rows.map((r) => localHour(r.ts).slice(0, 10)))].sort();
    const tokens = {};
    for (const row of rows) {
        if (row.tokens_today == null) continue;
        const byDay = (tokens[name(row)] ??= {});
        const day = localHour(row.ts).slice(0, 10);
        byDay[day] = Math.max(byDay[day] ?? 0, row.tokens_today);
    }
    if (Object.keys(tokens).length > 0) {
        dv.header(4, "Tokens per day");
        window.renderChart({
            type: "bar",
            data: {
                labels: days.map((d) => d.slice(5)),
                datasets: Object.entries(tokens).map(([label, byDay], i) => ({
                    label,
                    data: days.map((d) => byDay[d] ?? 0),
                    backgroundColor: color(i),
                })),
            },
            options: { scales: { x: { stacked: true }, y: { stacked: true } } },
        }, dv.container);
    }
}
```
````

The log's `ts` is UTC; the charts show days and hours in your computer's local time. Providers that report no limit windows (OpenRouter, ElevenLabs, Fish) appear only in the tokens chart, or not at all; their `cost` and `credits` fields are in each line for a chart of your own.

## Trying it with demo data

`scripts/demo-usage-log.ts` writes a week of made-up lines for two providers, so the charts can be seen before Ledger has logged anything:

```sh
bun scripts/demo-usage-log.ts > "<vault>/_data/ai-usage.jsonl"
```
