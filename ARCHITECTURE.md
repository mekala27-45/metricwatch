# Architecture

## Modules

- `model`: points, series, seasonality buckets, detectors, incidents,
  gaps, and the refusal error type.
- `time`: civil date conversion and timestamp parsing. Offsets
  convert to UTC at ingest so seasonal buckets are stable.
- `json`: minimal JSON reader with a depth cap, plus escaping and
  number formatting for reports.
- `ingest`: CSV, JSON array, and JSON lines loading. Sorting,
  duplicate handling, and refusal rules live here.
- `config`: detector configuration with defaults and whole file
  validation that lists every problem.
- `stats`: median, MAD sigma, robust scale fallbacks, EWMA and CUSUM
  steps.
- `detect`: baseline construction, the four detectors, gap finding,
  incident merging, scoring, and ranking.
- `sample`: deterministic clean and planted series used by the demo,
  evaluation, examples, and demo page, so every surface shows the
  same numbers.
- `eval`: labeled evaluation gates.
- `report`: Markdown, HTML, and JSON export from one analysis object.
- `main`: command line with demo, eval, and analyze.

## Decisions and tradeoffs

Median and MAD over mean and standard deviation. A spike inside the
baseline window moves the median barely, while a mean based baseline
chases the anomaly and then flags the recovery. The cost is lower
statistical efficiency on truly normal data, which matters less than
not paging on the calendar.

Seasonal pool or no score. When seasonality is configured but the
same bucket history is still thin, the point is skipped. The earlier
fallback to the full window fed weekly pattern residuals into EWMA
and CUSUM, which accumulated and paged on clean hourly data. Skipping
is honest: the baseline is not ready yet.

Robust trend projection. The expected level is the pool median moved
by a first third versus last third slope. Without it, a growing
metric has persistently positive residuals and CUSUM eventually calls
growth a level shift. Thirds medians keep one spike from tilting the
slope the way least squares would.

Scale floor at 1 percent of level. With a handful of same bucket
points the sample MAD can be tiny by chance, turning ordinary noise
into a double digit z score. The floor trades a little sensitivity on
near constant metrics for z scores that stay interpretable. The
minimum relative change gate is the business level guard on top.

Layered false alarm control. No single mechanism carries the whole
load: threshold grows with series length, relative move gate, EWMA
and CUSUM need sustained evidence, change point needs sign agreement
across the following points, and the cooldown merges repeats. Each
layer is simple to reason about and the clean seasonal evaluation
gate proves the combination stays silent.

Change point start pinning. A before and after median scan fires a
few points before a shift if only window medians are compared,
because the after window is mostly shifted before the shift starts.
Requiring the split point itself to already be deviant in the shift
direction pins the incident start to the first shifted point, which
the planted evaluation checks exactly.

Gaps are data. Missing intervals are never interpolated. A gap is
listed always and becomes an incident past a configured size, because
a silent pipeline and a quiet metric look identical in a chart and
very different in an incident review.

Refusal over partial application. Invalid config, conflicting
duplicates, empty values, and too short series refuse with every
problem listed. A detector that guesses on bad input produces
confident nonsense, which is worse than no answer.

Zero external crates. JSON, CSV, dates, and statistics are small
enough to own, and the build stays reproducible offline with no
supply chain surface. The JSON reader caps nesting depth so hostile
input ends with an error.
