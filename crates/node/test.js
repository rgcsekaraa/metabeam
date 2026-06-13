const { test } = require("node:test");
const assert = require("node:assert");
const zlib = require("node:zlib");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const metabeam = require("./index.js");

function pngChunk(ctype, body) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(body.length);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(zlib.crc32(Buffer.concat([Buffer.from(ctype), body])) >>> 0);
  return Buffer.concat([len, Buffer.from(ctype), body, crc]);
}

function tinyPng() {
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(2, 0);
  ihdr.writeUInt32BE(3, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  return Buffer.concat([
    sig,
    pngChunk("IHDR", ihdr),
    pngChunk("tEXt", Buffer.from("Author\x00tester")),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

test("parseBytes returns an object with namespaces", () => {
  const report = metabeam.parseBytes(tinyPng());
  assert.strictEqual(typeof report, "object");
  assert.ok("file" in report);
  assert.ok("png" in report);
});

test("parseBytes reads PNG geometry", () => {
  const report = metabeam.parseBytes(tinyPng());
  assert.strictEqual(report.png.width, 2);
  assert.strictEqual(report.png.height, 3);
  assert.strictEqual(report.png.color_type, "RGBA");
});

test("parseBytes reads a text chunk", () => {
  const report = metabeam.parseBytes(tinyPng());
  assert.strictEqual(report.png.text.Author, "tester");
});

test("file namespace carries hash and MIME", () => {
  const report = metabeam.parseBytes(tinyPng());
  assert.strictEqual(report.file.mime_detected, "image/png");
  assert.strictEqual(report.file.sha256.length, 64);
});

test("parse reads from a path", () => {
  const p = path.join(os.tmpdir(), "metabeam_node_sample.png");
  fs.writeFileSync(p, tinyPng());
  try {
    const report = metabeam.parse(p);
    assert.strictEqual(report.png.width, 2);
    assert.strictEqual(report.file.name, "metabeam_node_sample.png");
  } finally {
    fs.unlinkSync(p);
  }
});

test("parse throws on a missing file", () => {
  assert.throws(() => metabeam.parse("/this/does/not/exist"));
});

test("parseBytes on empty input does not throw", () => {
  const report = metabeam.parseBytes(Buffer.alloc(0));
  assert.strictEqual(report.file.size_bytes, 0);
});

test("parseBytes on garbage does not throw", () => {
  const report = metabeam.parseBytes(Buffer.from([0, 1, 2, 255, 42]));
  assert.ok("file" in report);
});

test("extension mismatch is visible", () => {
  const p = path.join(os.tmpdir(), "metabeam_node_spoofed.txt");
  fs.writeFileSync(p, tinyPng());
  try {
    const report = metabeam.parse(p);
    assert.strictEqual(report.file.extension_claimed, "txt");
    assert.strictEqual(report.file.mime_detected, "image/png");
  } finally {
    fs.unlinkSync(p);
  }
});
