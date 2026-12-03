// 职责：在 127.0.0.1:0 模拟兼容模型，验证剪裁载荷与成功/错误返回形状。
// 输入：隔离库中的合成素材和明确的测试密钥/模型，无公网依赖。
// 输出：测试连接与四次分析的脱敏请求证据、可重复的中文结果。
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { writeFileSync, unlinkSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { listen, note, rootName, scrub, secret } from './smoke-step13a-runtime.mjs';

export const model = 'offline-step13a-multimodal';
export const fixtures = [
  {
    filename: 'fixture-image.png', kind: 'image',
    asset_category: '平面图片', summary: '蓝色矩形画面,光线均匀,没有前景物体。',
    moods: ['沉静'], keywords: ['钢蓝', '极简'], media_traits: '横向画幅，颜色均匀。',
  },
  {
    filename: 'fixture-audio.wav', kind: 'audio',
    asset_category: '音效SFX', summary: '单一、持续的音调,没有人声或环境噪音。',
    moods: ['平和'], keywords: ['纯音', '正弦波'], media_traits: '单声道，短片段。',
  },
  {
    filename: 'fixture-video.mp4', kind: 'video',
    asset_category: '空镜视频', summary: '亮红、亮绿与亮蓝画面依次切换。',
    moods: ['活泼'], keywords: ['动画', '彩条'], media_traits: '三帧横向视图。',
  },
  {
    filename: 'fixture-queue.png', kind: 'image',
    asset_category: '参考素材', summary: '亮黄色背景,没有文字或其他物体。',
    moods: ['明快'], keywords: ['金黄', '色块'], media_traits: '横向纯色画面。',
  },
];

function runTool(exe, args) {
  const result = spawnSync(exe, args, { stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 2 * 1024 * 1024, timeout: 6000, windowsHide: true });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr?.toString());
  return result.stdout;
}

function decode(encoded) {
  assert.equal(typeof encoded, 'string', 'Missing media base64');
  const data = Buffer.from(encoded, 'base64');
  assert(data.length > 24 && data.toString('base64') === encoded, 'Media was not clean base64');
  return data;
}

function withMediaFile(context, extension, bytes, inspect) {
  // Feed seekable local files, avoiding stdin pipe EOF on Windows when the decoder stops early.
  const file = join(context.root, `mock-media.${extension}`);
  writeFileSync(file, bytes, { flag: 'wx' });
  try { return inspect(file); }
  finally { unlinkSync(file); }
}

function streams(exe, file) {
  const payload = runTool(exe, ['-hide_banner', '-loglevel', 'error', '-show_streams', '-of', 'json', '-i', file]);
  return JSON.parse(payload.toString()).streams;
}

function verifyAudio(context, part, source) {
  assert.equal(part.input_audio?.format, 'mp3', 'Incorrect audio media type');
  const data = decode(part.input_audio?.data);
  assert(!data.equals(source), 'Original WAV was uploaded');
  return withMediaFile(context, 'mp3', data, (file) => {
    const tracks = streams(context.ffprobe, file);
    assert.equal(tracks.length, 1);
    assert.equal(tracks[0].codec_name, 'mp3');
    assert.equal(tracks[0].sample_rate, '24000');
    assert.equal(tracks[0].channels, 1);
    const pcm = runTool(context.ffmpeg, ['-hide_banner', '-loglevel', 'error', '-i', file, '-f', 's16le', 'pipe:1']);
    const seconds = pcm.length / (24000 * 2);
    assert(seconds >= 24.8 && seconds <= 25, `Expected at most 25s decoded, got ${seconds}s`);
    return { kind: 'audio', bytes: data.length, seconds };
  });
}

function verifyCollage(context, file, width, height) {
  assert(width <= 960 && height <= 320 && width % 3 === 0, `Invalid three-frame collage: ${width}×${height}`);
  assert(Math.abs(width / 3 / height - 16 / 9) < 0.05, 'Video tile aspect ratio changed');
  const pixels = runTool(context.ffmpeg, ['-hide_banner', '-loglevel', 'error', '-i', file, '-frames:v', '1',
    '-pix_fmt', 'rgb24', '-c:v', 'rawvideo', '-threads', '1', '-f', 'rawvideo', 'pipe:1']);
  assert.equal(pixels.length, width * height * 3);
  const centerPixels = [0, 1, 2].map((tile) => {
    const offset = (Math.floor(height / 2) * width + Math.floor((tile + 0.5) * width / 3)) * 3;
    const rgb = [...pixels.subarray(offset, offset + 3)];
    assert(rgb.every((channel, i) => i === tile ? channel > 180 : channel < 70),
      `Collage tile ${tile + 1} did not depict the expected RGB segment: ${rgb.join(',')}`);
    return rgb;
  });
  return { frames: 3, centerPixels };
}

function verifyImage(context, kind, part, source) {
  const match = /^data:image\/(webp|jpeg);base64,(.+)$/.exec(part.image_url?.url);
  assert(match, 'Image must be a transformed WebP/JPEG data URI');
  const [, format, encoded] = match;
  const data = decode(encoded);
  assert(!data.equals(source), 'Original input file was uploaded');
  return withMediaFile(context, format, data, (file) => {
    const tracks = streams(context.ffprobe, file);
    assert.equal(tracks.length, 1);
    const [{ width, height, codec_name: codec }] = tracks;
    assert.equal(codec, format === 'jpeg' ? 'mjpeg' : 'webp');
    assert(width > 0 && height > 0, 'Encoded frame has no dimensions');
    const evidence = { kind, bytes: data.length, dimensions: `${width}x${height}`, format };
    if (kind === 'video') {
      assert.equal(format, 'jpeg');
      return { ...evidence, ...verifyCollage(context, file, width, height) };
    }
    const edge = format === 'webp' ? 360 : 512;
    assert(Math.max(width, height) <= edge, `Image exceeded cap: ${width}×${height}`);
    assert(Math.abs(width / height - 16 / 9) < 0.05, 'Image aspect ratio changed');
    return evidence;
  });
}

function inspect(context, expected, body, sources) {
  assert.equal(body.model, model, 'Incorrect model');
  assert(Array.isArray(body.messages), 'Missing chat messages');
  const parts = body.messages.flatMap(({ content }) => Array.isArray(content) ? content : []);
  const binary = parts.filter(({ type }) => type !== 'text');
  if (!expected) {
    assert.equal(binary.length, 0, 'Connection test sent media');
    assert(body.messages.some(({ content }) => typeof content === 'string' || content.some((part) => part.type === 'text')),
      'Connection test sent no text');
    return { kind: 'probe', bytes: 0 };
  }
  assert(parts.some(({ type }) => type === 'text'), 'Analysis sent no instruction');
  const { kind, filename } = expected;
  const source = sources.get(filename);
  const expectedMedia = kind === 'audio' ? 'input_audio' : 'image_url';
  assert.equal(binary.length, 1, 'Analysis must send one media part');
  assert.equal(binary[0].type, expectedMedia, 'Analysis used the wrong media type');
  if (kind === 'video') {
    assert(parts.some(({ type, text }) => type === 'text' &&
      text.includes('视频实际时长 3.000 秒；从左到右依次采样于 15%、50%、85%。')), 'Video request lacked duration or sample order');
  }
  const evidence = kind === 'audio' ? verifyAudio(context, binary[0], source) : verifyImage(context, kind, binary[0], source);
  assert(evidence.bytes <= 256 * 1024, 'Analysis sent oversized attachments');
  return evidence;
}

export async function startMock(context) {
  const sources = new Map(await Promise.all(fixtures.map(async ({ filename }) =>
    [filename, await readFile(join(context.root, rootName, filename))])));
  const fixturesByIndex = [null, ...fixtures];
  const requests = [];
  const errors = [];
  let origin;
  let count = 0;
  const server = createServer(async (req, res) => {
    const index = count++;
    try {
      assert(index < fixturesByIndex.length, 'Unexpected extra request');
      assert(req.socket.remoteAddress === '127.0.0.1', 'Mock request was not loopback');
      assert.equal(req.method, 'POST');
      assert.equal(req.url, '/v1/chat/completions');
      assert.equal(req.headers.host, new URL(origin).host);
      assert(req.headers.authorization === `Bearer ${secret}`, 'Expected only the synthetic Bearer key');
      assert.match(req.headers['content-type'] ?? '', /^application\/json\b/i);
      let bytes = 0;
      const chunks = [];
      for await (const chunk of req) {
        bytes += chunk.length;
        assert(bytes <= 390 * 1024, 'Overlarge HTTP body');
        chunks.push(chunk);
      }
      const text = Buffer.concat(chunks).toString('utf8');
      assert(!text.includes(secret), 'Key leaked into request body');
      assert(!text.includes(rootName) && !fixtures.some(({ filename }) => text.includes(filename)), 'Local fixture path leaked');
      const body = JSON.parse(text);
      assert(!JSON.stringify(body).includes(note.slice(0, note.indexOf('\n'))), 'Handwritten note leaked');
      const fixture = fixturesByIndex[index];
      const request = inspect(context, fixture, body, sources);
      const { filename, kind, ...suggestion } = fixture ?? {};
      const fenced = kind === 'video';
      const json = fixture ? JSON.stringify(suggestion) : null;
      const content = fenced ? `\`\`\`json\n${json}\n\`\`\`` : (json ?? 'OK');
      requests.push(fenced ? { ...request, fencedResponse: true } : request);
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content } }] }));
    } catch (error) {
      errors.push(scrub(error.stack ?? error));
      res.writeHead(422, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'Offline fixture payload failed validation' } }));
    }
  });
  server.requestTimeout = 10000;
  const port = await listen(server);
  origin = `http://127.0.0.1:${port}`;
  return {
    origin, requests, errors,
    close: () => new Promise((resolve, reject) => server.close((error) => error ? reject(error) : resolve())),
  };
}
