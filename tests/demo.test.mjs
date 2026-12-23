import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const html = readFileSync(new URL("../docs/index.html", import.meta.url), "utf8");

// The demo is self-contained. Capture its handlers and rendered SVG
// without adding a browser dependency to the Rust build.
function openDemo() {
  const elements = new Map();
  for (const [, id] of html.matchAll(/ id="([^"]+)"/g)) {
    elements.set(id, {
      setAttribute(key, value) { this[key] = value; },
      addEventListener(type, fn) { this[type] = fn; },
    });
  }
  const get = id => elements.get(id);
  const slider = get("threshold");
  slider.value = slider.defaultValue = html.match(/id="threshold"[^>]* value="([^"]+)"/)[1];
  const script = html.match(/<script>([\s\S]+?)<\/script>/)[1];
  runInNewContext(script, { document: { getElementById: get } }, { timeout: 2000 });
  return get;
}

test("point thresholds change live flags without relabeling default incidents", () => {
  const get = openDemo();
  const slider = get("threshold");
  const ranking = get("alerts").innerHTML;
  assert.equal((ranking.match(/<article/g) ?? []).length, 4);
  assert.equal(String(get("scored").textContent), "53");
  for (const [sigma, flags] of [[3, 9], [4, 9], [8, 8], [20, 7], [40, 2], [60, 0]]) {
    slider.value = String(sigma);
    slider.input();
    assert.equal((get("chart").innerHTML.match(/<circle/g) ?? []).length, flags);
    assert.equal(String(get("flag-count").textContent), String(flags));
    assert.equal(slider["aria-valuetext"], sigma.toFixed(1) + " sigma, " + flags + " point flags");
    assert.equal(get("alerts").innerHTML, ranking);
  }
  get("reset").click();
  assert.equal(slider.value, "4");
  assert.equal(String(get("flag-count").textContent), "9");
});

test("switching presets clears stale alerts and breaks both lines across missing days", () => {
  const get = openDemo();
  const moves = () => [...get("chart").innerHTML.matchAll(/<path d="([^"]+)"/g)]
    .map(([, path]) => path.match(/M/g).length);
  assert.deepEqual(moves(), [2, 2]);
  get("btn-clean").click();
  assert.equal(get("btn-clean")["aria-pressed"], "true");
  assert.equal(get("btn-planted")["aria-pressed"], "false");
  assert.equal(String(get("observed").textContent), "84");
  assert.equal(String(get("scored").textContent), "56");
  assert.equal(String(get("flag-count").textContent), "0");
  assert.equal(String(get("incident-count").textContent), "0");
  assert.match(get("alerts").innerHTML, /No incidents/);
  assert.doesNotMatch(get("chart").innerHTML, /<circle|missing days/);
  assert.deepEqual(moves(), [1, 1]);
  get("btn-planted").click();
  assert.deepEqual(moves(), [2, 2]);
  assert.equal(String(get("observed").textContent), "81");
  assert.equal(String(get("incident-count").textContent), "4");
});
