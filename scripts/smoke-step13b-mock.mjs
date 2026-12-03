// 职责：提供仅回环的识别、语义扩写和限流 Mock，断言请求载荷的边界。
// 输入：两个合成素材、测试密钥、用户显式提交的查询。
// 输出：不含原始请求或密钥的回环请求证据、确定性的识别和扩写结果。
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { listen, scrub, secret } from './smoke-step13a-runtime.mjs';

export const model = 'offline-step13b-fixture';
export const localQuery = '找一些钢琴配乐用于片头';
export const expansionQuery = '请帮我表达安详';
export const fixtures = [
  {
    folder: 'LibraryAlpha', filename: 'alpha-source.wav', media: 'input_audio', note: '手写内容只在本地甲库',
    result: { asset_category: 'BGM配乐', summary: '温和的钢琴配乐,旋律缓慢。', moods: ['安静'], keywords: ['钢琴'], media_traits: '音乐音色柔和。' },
  },
  {
    folder: 'LibraryBeta', filename: 'beta-source.png', media: 'image_url', note: '手写内容只在本地乙库',
    result: { asset_category: '平面图片', summary: '金色纯色画面,光线均匀。', moods: ['明快'], keywords: ['金黄'], media_traits: '横向画幅。' },
  },
];

export async function fixtureDigests(root) {
  return Promise.all(fixtures.map(async ({ folder, filename }) =>
    createHash('sha256').update(await readFile(join(root, folder, filename))).digest('hex')));
}

function validateBody(body, index) {
  assert.equal(body.model, model);
  assert(Array.isArray(body.messages));
  const fixture = fixtures[index];
  if (fixture) {
    const parts = body.messages.flatMap(({ content }) => Array.isArray(content) ? content : []);
    const attachments = parts.filter(({ type }) => type !== 'text');
    assert.equal(attachments.length, 1);
    assert.equal(attachments[0].type, fixture.media);
    return { evidence: { kind: 'recognize', media: fixture.media }, result: fixture.result };
  }
  assert(index === 2 || index === 3, 'Unexpected extra request');
  assert.deepEqual(Object.keys(body).sort(), ['max_tokens', 'messages', 'model']);
  assert.equal(body.max_tokens, 512);
  assert.equal(body.messages.length, 2);
  const [system, user] = body.messages;
  assert.deepEqual(Object.keys(system).sort(), ['content', 'role']);
  assert.equal(system.role, 'system');
  assert.equal(typeof system.content, 'string');
  assert.match(system.content, /categories/);
  assert.match(system.content, /moods/);
  assert.match(system.content, /keywords/);
  assert(!system.content.includes('data:') && !system.content.includes(localQuery) && !system.content.includes(expansionQuery));
  const query = index === 2 ? expansionQuery : localQuery;
  assert.deepEqual(user, { role: 'user', content: query });
  const status = index === 2 ? 200 : 429;
  return { evidence: { kind: 'semantic', status, textOnly: true, query },
    result: { categories: ['BGM配乐'], moods: ['安静'], keywords: ['钢琴'] }, status };
}

export async function startMock(root) {
  const requests = [], errors = [];
  let count = 0;
  let origin;
  const privateValues = [secret, root, ...fixtures.flatMap(({ folder, filename, note, result }) =>
    [folder, filename, note, result.summary, result.media_traits])];
  const server = createServer(async (req, res) => {
    const index = count++;
    try {
      assert.equal(req.socket.remoteAddress, '127.0.0.1');
      assert.equal(req.method, 'POST');
      assert.equal(req.url, '/v1/chat/completions');
      assert.equal(req.headers.host, new URL(origin).host);
      assert(req.headers.authorization === `Bearer ${secret}`, 'Expected the synthetic Bearer credential');
      assert.match(req.headers['content-type'] ?? '', /^application\/json\b/i);
      const chunks = [];
      let size = 0;
      for await (const chunk of req) {
        size += chunk.length;
        assert(size <= 390 * 1024, 'HTTP body oversized');
        chunks.push(chunk);
      }
      const body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
      const wire = JSON.stringify(body);
      assert(privateValues.every((value) => !wire.includes(value)), 'Local fixture metadata or key leaked into wire body');
      const { evidence, result, status = 200 } = validateBody(body, index);
      requests.push({ ...evidence, bodyBytes: size });
      res.writeHead(status, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify(status === 429 ? { error: { message: 'MOCK_RATE_LIMIT_RAW_SENTINEL' } }
        : { choices: [{ message: { role: 'assistant', content: JSON.stringify(result) } }] }));
    } catch (error) {
      errors.push(scrub(error.stack ?? error));
      res.writeHead(422, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'Offline Mock contract violation' } }));
    }
  });
  server.requestTimeout = 10000;
  const port = await listen(server);
  origin = `http://127.0.0.1:${port}`;
  return { origin, requests, errors, close: () => new Promise((resolve, reject) =>
    server.close((error) => error ? reject(error) : resolve())) };
}
