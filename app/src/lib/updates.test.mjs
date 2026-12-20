// Run with: node --test src/lib/updates.test.mjs
import assert from "node:assert/strict";
import { test } from "node:test";
import { isNewer } from "./updates.ts";

test("compares versions by number", () => {
  assert.ok(isNewer("v0.10.0", "0.9.0"));
  assert.ok(!isNewer("v0.1.0", "0.1.0"));
  assert.ok(!isNewer("v0.9.0", "0.10.0"));
  assert.ok(!isNewer("v0.1.0-rc.1", "0.1.0"));
  assert.ok(isNewer("v0.1.0", "0.1.0-rc.1"));
  assert.ok(isNewer("v0.1.0-rc.10", "0.1.0-rc.2"));
  assert.ok(isNewer("v0.2.0-beta.1", "0.1.0"));
});
