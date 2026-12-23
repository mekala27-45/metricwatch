# metricwatch

Dashboard anomaly detector in Rust. It watches one metric series at a
time, builds a robust seasonal baseline for every point, runs four
detectors over the standardized residuals, and merges raw flags into
ranked incidents, so a Saturday peak does not page anyone and a real
level shift pages once, at the top.

Live demo: https://mekala27-45.github.io/metricwatch/

## Why this exists

Dashboard alerts usually fail in one of two directions. A fixed
threshold pages every weekend and every successful campaign, so the
team learns to ignore it. A mean and standard deviation baseline
chases the anomaly itself, then calls the recovery anomalous. Both
come from comparing a point against the wrong history. metricwatch
compares each point against the same seasonal bucket (same weekday,
same hour of day, or same hour of week), with a median and MAD
baseline that a spike inside the window barely moves, and a robust
trend projection so steady growth is not read as permanent drift.

## How detection works

For every scored point:

1. Baseline pool: the previous `baseline_window` points, narrowed to
   the same seasonal bucket when at least `min_seasonal` such points
   exist. When seasonality is configured but the bucket is still too
   thin, the point is not scored at all rather than compared against
   the wrong history.
2. Expected level: pool median projected forward by a robust slope
   from first third versus last third medians.
3. Scale: MAD of detrended pool residuals, with interquartile and
   level fraction fallbacks for flat baselines, floored at 1 percent
   of the expected level so rounding noise cannot become a huge
   z score.
4. Detectors over the standardized residual:
   - Point: robust z score past the threshold.
   - EWMA: smoothed residual past its threshold, for slow drift.
   - CUSUM: two sided cumulative sum past the decision interval, for
     sustained level shifts. The side that fires resets.
   - Change point: median residual of the next 7 points against the
     previous 14, pinned to the first already deviant point so the
     reported start is the first shifted point, not a few points
     early.
5. False alarm control is layered: the point threshold rises with
   series length through a sqrt(2 ln n) floor, every flag needs a
   minimum relative move from expected, and flags within the
   cooldown merge into one incident.
6. Missing intervals are gaps. They are listed with their missing
   count and become incidents past a configured size. Nothing is
   interpolated.

Incidents carry kind (spike, drop, level shift, drift, gap),
severity, a ranking score that caps peak strength and adds detector
corroboration, duration, and move size, plus peak value, expected
value, peak z, and relative change as evidence.

## Usage

```sh
cargo run -- demo
cargo run -- eval
cargo run -- analyze examples/daily_signups.csv --config examples/config.json --metric daily_signups --out reports
```

Input formats: CSV with a timestamp column and a value column, a JSON
array of points, or JSON lines. Timestamps may be dates, datetimes
with offsets, or epoch seconds; offsets convert to UTC at ingest so
seasonal buckets never depend on the export timezone. Rows may arrive
out of order. A repeated timestamp counts once when its parsed numeric
values are equal. Any difference rejects the batch, even for measurements
smaller than 1e-12. The baseline needs at least 14 distinct timestamps.
Omit a missing observation so the gap stays visible. Clock fields must use
digits, seconds run from 00 to 59, and UTC offsets can be at most
14 hours in either direction.

Reports export to Markdown, HTML with escaped values and no scripts,
and JSON. Exit codes: 0 no incidents, 1 incidents found or evaluation
failure, 2 refused input.

Use `--out reports` to refresh `report.md`, `report.html` and
`report.json`. Before writing any report, the CLI checks all three
paths. It refuses a report that points to the data, the configuration
or another report. Report destinations must be regular files when they
exist. Symbolic links are refused. On Unix the check also detects hard
links. A missing value after `--config`, `--metric` or `--out` exits
with code 2.

A run with no scored observations exits with code 2. For example, the
default weekly baseline needs four earlier observations on the same
weekday. With one sample every day, the first score is on day 29.
For hourly data with `hour_of_week` and four prior weeks, use a
`baseline_window` of at least 672 points and supply at least 673
consecutive hours.

## Configuration

Every field is optional; invalid files are refused with every problem
listed, never partially applied.

| Key | Default | Meaning |
| --- | --- | --- |
| seasonality | day_of_week | none, hour_of_day, day_of_week, hour_of_week |
| baseline_window | 56 | points of history per baseline |
| min_baseline | 21 | history needed before scoring starts |
| min_seasonal | 4 | same bucket points needed to trust the seasonal pool |
| z_threshold | 4.0 | point detector threshold in sigma |
| ewma_alpha | 0.3 | EWMA smoothing factor |
| ewma_threshold | 3.0 | EWMA threshold in sigma |
| cusum_k | 0.5 | CUSUM drift allowance in sigma |
| cusum_h | 5.0 | CUSUM decision interval in sigma |
| change_threshold | 4.0 | change point shift threshold in sigma |
| min_relative_change | 0.12 | minimum relative move for any flag |
| cooldown_points | 3 | flags this close merge into one incident |
| direction | both | both, up, or down |
| expected_interval_seconds | 0 | spacing override, 0 infers the median gap |
| gap_alert_missing | 2 | missing intervals needed for a gap incident |

## Sample result

The demo series is 84 days of daily signups with a weekly pattern and
steady growth. The clean series produces no incidents. The planted
series adds a three day gap, a spike, a drop, and a sustained level
shift, and the detector reports exactly those four incidents at the
planted start days, ranked level shift first.

### Interactive demo

Switching the series updates the observed and scored counts, the chart
and the ranked incidents. The slider changes only the point threshold.
At 4 sigma the planted series has 9 point flags on 53 scored days.
At 40 sigma it has 2. The clean series has 56 scored days and no flags
at either threshold. The ranking always shows the selected series at
the default settings, after combining all four detectors and grouping
nearby alerts.

The page embeds the expected value, standardized residual and minimum
move decision for each scored day. `cargo test --test demo_snapshot`
compares this data and the ranking against the Rust detector. If the
sample changes, the failure prints the replacement data block for
`docs/index.html`. To exercise the page controls with Node.js, run
`node --test tests/demo.test.mjs`.

## Evaluation

`cargo run -- eval` checks labeled cases: clean weekly seasonal
series silent, seasonal baseline mean absolute residual 12.0 against
129.5 for a flat baseline on the same data, planted incidents exact
with precision and recall 1.000, gap accounting exact, sustained
shift deduplicated into one incident, ranking order, clean hourly
hour of week series silent, and invalid config plus conflicting
duplicate refusals. Property tests cover bounded noise never paging
across seeds, scale invariance of verdicts, chronological and ranked
ordering invariants, flat series silence until a step, and byte
identical repeat runs.

## Architecture

See ARCHITECTURE.md for module boundaries and design decisions. Zero
external crates: the JSON reader, CSV reader, civil date conversion,
and statistics are built on the standard library so builds stay
reproducible offline.

## Limits

- One metric per run. Cross metric correlation and root cause ranking
  across a dashboard are out of scope.
- Seasonality is a single fixed bucket. Holiday calendars and moving
  events need explicit handling upstream.
- The change point scan is offline: it uses the next 7 points, so a
  shift is confirmed with a short delay in streaming use.
- A permanent legitimate level change keeps paging until the baseline
  window refills with the new level. Acknowledge and re-baseline is a
  workflow decision, not something the detector guesses.
- Very short series refuse rather than guess: scoring needs history.

## Roadmap

- Multi metric incident grouping by shared start time.
- Holiday and campaign calendars as baseline exclusions.
- Streaming mode with a bounded ring buffer and delayed change point
  confirmation.
- Alert feedback file to tune thresholds per metric from past pages.
