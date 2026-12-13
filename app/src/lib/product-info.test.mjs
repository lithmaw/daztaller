// Run with: node --test src/lib/product-info.test.mjs
import assert from "node:assert/strict";
import { test } from "node:test";
import { productFolders, productTags } from "./product-info.ts";

const g8 = "People\\Genesis 8 Female\\";
test("finds the product's own folder", () => {
  assert.deepEqual(productFolders("ABC Poses", [g8 + "Poses\\ABC\\Left", g8 + "Poses\\ABC\\Right"]), [g8 + "Poses\\ABC"]);
  assert.deepEqual(productFolders("Cyrus", [g8 + "Characters", g8 + "Characters\\M3D\\Cyrus"]), [g8 + "Characters\\M3D\\Cyrus"]);
  assert.deepEqual(productFolders("Phone Poses", ["Props\\Phone", "Props\\Phone\\A", g8 + "Poses\\Phone"]), [g8 + "Poses\\Phone", "Props\\Phone"]);
  assert.deepEqual(productFolders("Shapes", []), []);
});
test("tags by folder first, then name", () => {
  assert.deepEqual(productTags("ABC for Genesis 9", [g8 + "Poses\\ABC"]), { figures: ["Genesis 8 Female"], types: ["Poses"] });
  assert.deepEqual(productTags("Carlos for G8.1M", ["People\\@Cosplay\\Carlos"]), { figures: ["Genesis 8 Male"], types: ["Other"] });
  assert.deepEqual(productTags("Sky HDRI", ["Environments\\Sky"]), { figures: [], types: ["Environments", "HDR"] });
});
