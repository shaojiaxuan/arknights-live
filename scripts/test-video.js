const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const { MjpegAvi } = require('../dist/live/avi');
const { VideoRecorder, findFfmpeg, findFfprobe } = require('../dist/live/video');
const { mapAbsTimeToVideo } = require('../dist/main/video-frames');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-video-'));
const opts = { file: path.join(dir, 'test.avi'), width: 320, height: 240, fps: 30, quality: 86 };

function testSegments() {
  const avi = new MjpegAvi(opts);
  // 模拟大文件偏移，不要求磁盘支持稀疏文件。所有索引、段头都走实际写入逻辑。
  const writes = new Map();
  avi.patch = (at, data) => writes.set(at, data);
  const jpeg = Buffer.alloc(101);
  for (let i = 0; i < 6; i++) {
    avi.addJpeg(jpeg);
    if (i < 5) avi.pos = avi.riffStart + 1024 ** 3 - 32;
  }
  avi.close();
  assert.equal(writes.get(avi.superAt + 4).readUInt32LE(), 6);
  assert.equal(writes.get(48).readUInt32LE(), 1);
  assert.equal(writes.get(140).readUInt32LE(), 6);
  assert.equal(writes.get(avi.dmlhAt).readUInt32LE(), 6);
  let start = 0;
  for (let i = 0; i < 6; i++) {
    const entry = writes.get(avi.superAt + 24 + 16 * i);
    const offset = Number(entry.readBigUInt64LE());
    if (i >= 4) assert.ok(offset > 2 ** 32);
    const ix = writes.get(offset);
    assert.equal(ix.toString('ascii', 0, 4), 'ix00');
    assert.equal(entry.readUInt32LE(8), ix.length);
    assert.equal(entry.readUInt32LE(12), 1);
    const pos = Number(ix.readBigUInt64LE(20)) + ix.readUInt32LE(32) - 8;
    assert.equal(writes.get(pos).toString('ascii', 0, 4), '00dc');
    if (i) assert.equal(writes.get(start).toString('ascii', 8), 'AVIX');
    start += writes.get(start + 4).readUInt32LE() + 8;
  }
  assert.equal(start, avi.bytes);
}

async function testTimeline() {
  const avi = new MjpegAvi(opts);
  const rec = new VideoRecorder(opts, async () => Buffer.alloc(101));
  const rows = [];
  rec.sink = {
    kind: 'mjpeg-avi',
    add: async (frame, i) => avi.addJpeg(frame, i),
    close: async end => { avi.holdUntil(end); avi.close(); },
    bytes: () => avi.bytes,
  };
  rec.index = { write: line => rows.push(JSON.parse(line)), end: cb => cb() };
  rec.startedAt = Date.now();
  const clock = global.performance;
  let now = 0;
  global.performance = { now: () => now };
  try {
    for (now = 0; now < 6000; now += 100) {
      rec.tick();
      await rec.queue;
    }
    const stats = await rec.stop();
    assert.equal(stats.frames, 60);
    assert.equal(stats.timelineFrames, 180);
    assert.equal(stats.errors, 0);
  } finally {
    global.performance = clock;
  }
  const data = fs.readFileSync(opts.file);
  assert.equal(data.readUInt32LE(140), 180);
  const idx = data.lastIndexOf('idx1') + 8;
  for (let i = 0; i < 180; i++) assert.equal(data.readUInt32LE(idx + i * 16 + 12), i % 3 ? 0 : 101);
  assert.equal(rows[50].i, 150);
  const info = { rows: [rows[50]], fps: 30, durationSec: 6 };
  assert.equal(mapAbsTimeToVideo(info, rows[50].at).sec, 5);
}

async function testFfmpegRealtime() {
  const ff = findFfmpeg();
  if (!ff) return;
  const w = 160, h = 90, stride = (w * 3 + 3) & ~3, img = stride * h;
  const makeBmp = (seed) => {
    const b = Buffer.alloc(54 + img);
    b.write('BM', 0, 'ascii');
    b.writeUInt32LE(54 + img, 2);
    b.writeUInt32LE(54, 10);
    b.writeUInt32LE(40, 14);
    b.writeInt32LE(w, 18);
    b.writeInt32LE(h, 22);
    b.writeUInt16LE(1, 26);
    b.writeUInt16LE(24, 28);
    b.writeUInt32LE(img, 34);
    b.fill(seed & 255, 54);
    return b;
  };
  const mp4 = path.join(dir, 'realtime.mp4');
  let n = 0;
  const rec = new VideoRecorder(
    { file: mp4, width: w, height: h, fps: 30, bitrateKbps: 1000, quality: 80 },
    async () => {
      await new Promise((r) => setTimeout(r, 90));
      return makeBmp((n++ * 50) + 20);
    },
  );
  await rec.start();
  await new Promise((r) => setTimeout(r, 1200));
  const stats = await rec.stop();
  assert.equal(stats.encoder, 'ffmpeg');
  assert.equal(stats.errors, 0, `ffmpeg 实时录制失败: ${rec.lastErrorMessage}`);
  assert.ok(stats.frames >= 5 && stats.bytes > 1000);
  const fp = findFfprobe();
  if (fp) {
    const probe = spawnSync(fp, ['-v', 'error', '-show_entries', 'format=duration', '-of', 'default=nk=1:nw=1', mp4], { encoding: 'utf8' });
    const dur = Number(probe.stdout.trim());
    assert.ok(dur >= 0.8 && dur <= 2.2, `MP4 实测时长异常: ${dur}s`);
  }
}

(async () => {
  try {
    testSegments();
    await testTimeline();
    await testFfmpegRealtime();
    console.log('PASS OpenDML 64-bit offsets, dropped frames and replay timeline');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
})().catch(err => { console.error(err); process.exitCode = 1; });
