use crate::detect::Analysis;
use crate::json::{escape, fmt_num};
use crate::model::Incident;
use crate::time::format_timestamp;

fn detectors(incident: &Incident) -> String {
    incident
        .detectors
        .iter()
        .map(|d| d.name())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn to_markdown(analysis: &Analysis) -> String {
    let mut out = String::new();
    out.push_str(&format!("# metricwatch report: {}\n\n", analysis.metric));
    out.push_str(&format!(
        "- Points: {} total, {} scored\n- Interval: {} seconds\n- Effective point threshold: {:.2} sigma\n- Gaps: {}\n- Incidents: {}\n\n",
        analysis.total_points,
        analysis.scored.len(),
        analysis.interval_seconds,
        analysis.effective_z_threshold,
        analysis.gaps.len(),
        analysis.incidents.len()
    ));
    if analysis.incidents.is_empty() {
        out.push_str("No incidents. The metric stayed inside its seasonal baseline.\n");
        return out;
    }
    out.push_str("## Incidents, ranked\n\n");
    out.push_str("| Rank | Kind | Severity | Score | Start | End | Flagged | Peak value | Expected | Peak z | Change | Detectors |\n");
    out.push_str("| --- | --- | --- | ---: | --- | --- | ---: | ---: | ---: | ---: | ---: | --- |\n");
    for (i, incident) in analysis.ranked().iter().enumerate() {
        out.push_str(&format!(
            "| {} | {} | {} | {:.1} | {} | {} | {} | {} | {} | {:.2} | {:+.1}% | {} |\n",
            i + 1,
            incident.kind.name(),
            incident.severity.name(),
            incident.score,
            format_timestamp(incident.start_ts),
            format_timestamp(incident.end_ts),
            incident.flagged_points,
            fmt_num(incident.peak_value),
            fmt_num(incident.expected),
            incident.peak_z,
            incident.relative_change * 100.0,
            detectors(incident)
        ));
    }
    if !analysis.gaps.is_empty() {
        out.push_str("\n## Gaps\n\n");
        for gap in &analysis.gaps {
            out.push_str(&format!(
                "- {} to {}: {} missing interval(s)\n",
                format_timestamp(gap.start_ts),
                format_timestamp(gap.end_ts),
                gap.missing
            ));
        }
    }
    out
}

pub fn to_json(analysis: &Analysis) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!(
        "  \"metric\": \"{}\",\n  \"total_points\": {},\n  \"scored_points\": {},\n  \"interval_seconds\": {},\n  \"effective_z_threshold\": {},\n",
        escape(&analysis.metric),
        analysis.total_points,
        analysis.scored.len(),
        analysis.interval_seconds,
        fmt_num(analysis.effective_z_threshold)
    ));
    out.push_str("  \"gaps\": [");
    let gaps: Vec<String> = analysis
        .gaps
        .iter()
        .map(|g| {
            format!(
                "{{\"start\":\"{}\",\"end\":\"{}\",\"missing\":{}}}",
                format_timestamp(g.start_ts),
                format_timestamp(g.end_ts),
                g.missing
            )
        })
        .collect();
    out.push_str(&gaps.join(","));
    out.push_str("],\n  \"incidents_ranked\": [");
    let incidents: Vec<String> = analysis
        .ranked()
        .iter()
        .map(|i| {
            format!(
                "{{\"kind\":\"{}\",\"severity\":\"{}\",\"score\":{},\"start\":\"{}\",\"end\":\"{}\",\"flagged_points\":{},\"peak_ts\":\"{}\",\"peak_value\":{},\"expected\":{},\"peak_z\":{},\"relative_change\":{},\"detectors\":[{}]}}",
                i.kind.name(),
                i.severity.name(),
                fmt_num(i.score),
                format_timestamp(i.start_ts),
                format_timestamp(i.end_ts),
                i.flagged_points,
                format_timestamp(i.peak_ts),
                fmt_num(i.peak_value),
                fmt_num(i.expected),
                fmt_num(i.peak_z),
                fmt_num(i.relative_change),
                i.detectors
                    .iter()
                    .map(|d| format!("\"{}\"", d.name()))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        })
        .collect();
    out.push_str(&incidents.join(","));
    out.push_str("]\n}\n");
    out
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Standalone HTML report. Values are escaped and there are no
/// scripts, so the file is safe to attach to a ticket.
pub fn to_html(analysis: &Analysis) -> String {
    let mut rows = String::new();
    for (i, incident) in analysis.ranked().iter().enumerate() {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{:.1}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{:.2}</td><td>{:+.1}%</td><td>{}</td></tr>\n",
            i + 1,
            incident.kind.name(),
            incident.severity.name(),
            incident.score,
            format_timestamp(incident.start_ts),
            incident.flagged_points,
            fmt_num(incident.peak_value),
            fmt_num(incident.expected),
            incident.peak_z,
            incident.relative_change * 100.0,
            html_escape(&detectors(incident))
        ));
    }
    if rows.is_empty() {
        rows.push_str("<tr><td colspan=\"11\">No incidents.</td></tr>\n");
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>metricwatch report: {metric}</title>\n<style>body{{font-family:system-ui,sans-serif;margin:2rem;color:#14202e}}table{{border-collapse:collapse}}th,td{{border:1px solid #c9d4e0;padding:0.4rem 0.6rem;text-align:left}}th{{background:#eef3f8}}</style>\n</head>\n<body>\n<h1>metricwatch report: {metric}</h1>\n<p>{total} points, {scored} scored, interval {interval} seconds, effective threshold {threshold:.2} sigma, {gaps} gap(s), {incidents} incident(s).</p>\n<table>\n<thead><tr><th>Rank</th><th>Kind</th><th>Severity</th><th>Score</th><th>Start</th><th>Flagged</th><th>Peak value</th><th>Expected</th><th>Peak z</th><th>Change</th><th>Detectors</th></tr></thead>\n<tbody>\n{rows}</tbody>\n</table>\n</body>\n</html>\n",
        metric = html_escape(&analysis.metric),
        total = analysis.total_points,
        scored = analysis.scored.len(),
        interval = analysis.interval_seconds,
        threshold = analysis.effective_z_threshold,
        gaps = analysis.gaps.len(),
        incidents = analysis.incidents.len(),
        rows = rows
    )
}
