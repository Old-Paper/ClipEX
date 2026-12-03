// 职责：以 Node Test Runner 断言生产版素材网规则，不维护第二份解析器。
// 输入：合成站点路径、文件名、许可链接和证书文本。
// 输出：离线 TAP；Windows 通过 cmd /c 构建并运行 Rust 规则样例。
import { spawnSync } from 'node:child_process';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { pixabayHome, readPixabayLanguage, savePixabayLanguage } from '../src/portal/preferences.ts';

test('Pixabay 语言偏好默认英文、持久化中文且不修改已打开页面', (t) => {
  const key = 'clipex.portal.pixabay-language';
  const entries = new Map();
  const originalWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
  t.after(() => {
    if (originalWindow) Object.defineProperty(globalThis, 'window', originalWindow);
    else delete globalThis.window;
  });
  Object.defineProperty(globalThis, 'window', { configurable: true, value: {
    localStorage: { getItem: (key) => entries.get(key), setItem: (key, value) => entries.set(key, value) },
  } });
  assert.equal(readPixabayLanguage(), 'en');
  entries.set(key, 'invalid json');
  assert.equal(readPixabayLanguage(), 'en');
  entries.set(key, '"fr"');
  assert.equal(readPixabayLanguage(), 'en');
  const site = { id: 'pixabay', url: 'https://pixabay.com/zh/' };
  const active = pixabayHome(site, readPixabayLanguage());
  assert.equal(active.url, 'https://pixabay.com/');
  savePixabayLanguage('zh');
  assert.equal(entries.get(key), '"zh"');
  assert.equal(readPixabayLanguage(), 'zh');
  assert.equal(pixabayHome(site, readPixabayLanguage()).url, 'https://pixabay.com/zh/');
  assert.equal(active.url, 'https://pixabay.com/');
  const other = { id: 'pexels', url: 'https://www.pexels.com/' };
  assert.equal(pixabayHome(other, 'zh'), other);
});

const presets = [
  ['pixabay', 'https://pixabay.com/', 'music/ambient-cinematic-whoosh-248192/', '248192'],
  ['pexels', 'https://www.pexels.com/', 'photo/mountains-123456/', '123456'],
  ['mixkit', 'https://mixkit.co/', 'free-stock-video/river-in-the-rain-321/', 'river-in-the-rain-321'],
  ['freesound', 'https://freesound.org/', 'people/Artist/sounds/321456/', '321456'],
  ['freepd', 'https://freepd.com/', 'music/Example%20Track.mp3', 'Example Track'],
  ['unsplash', 'https://unsplash.com/', 'photos/winter-mountains-9ApMlYVCEVM', '9ApMlYVCEVM'],
  ['openverse', 'https://openverse.org/', 'audio/3ad3d638-837e-4c87-aae8-17d9052282af', '3ad3d638-837e-4c87-aae8-17d9052282af'],
];
const legalUrls = ['https://example.com/path', 'https://example.com/sounds'];
const illegalUrls = [
  'https://example.com:8443/sounds',
  'http://example.test/', 'file:///C:/test', 'javascript:alert(1)', 'https://',
  'https://user:pass@example.test/', 'https://example.test/%2e%2e/a',
];
const media = ([site, origin, path], license_url = '', filename = 'sample.mp3') => ({
  rule: 'media', site, page: new URL(path, origin).href, filename,
  metadata: { license_url },
});
const licenses = [
  ['https://creativecommons.org/publicdomain/zero/1.0/', 'royalty_free'],
  ['https://creativecommons.org/publicdomain/mark/1.0/', 'royalty_free'],
  ['https://creativecommons.org/licenses/by/4.0/', 'attribution_required'],
  ['https://creativecommons.org/licenses/by-nc/4.0/', 'unverified'],
  ['https://notcreative.example/licenses/by/4.0/', 'unverified'],
];
const licensesCases = [presets[3], presets[6]].flatMap((preset) => licenses.map(([url]) => media(preset, url)));
const pixabayLanguages = [
  ['music/winter-track-641001/', '641001', 'music', 'sample.mp3'],
  ['zh/music/winter-track-641001/', '641001', 'music', 'sample.mp3'],
  ['abcde/sound-effects/winter-wind-641002/', '641002', 'sfx', 'sample.mp3'],
  ['pt-BR/videos/winter-lake-641003/', '641003', 'video', 'sample.mp4'],
  ['zh-Hans/gifs/winter-snow-641004/', '641004', 'image', 'sample.gif'],
  ['abcdef/music/winter-track-641001/', '', 'other', 'sample.mp3'],
  ['//www.pixabay.com/zh/music/winter-track-641001/', '', 'other', 'sample.mp3'],
];
const pixabayCases = pixabayLanguages.map(([path, , , filename]) =>
  media(['pixabay', presets[0][1], path], '', filename));
const certs = [
  'PIXABAY CONTENT LICENSE CERTIFICATE\nAudio File ID: 248192\nArtist: Fixture',
  'PIXABAY LICENSE CERTIFICATE\nSound Effect ID: 9933\nTitle: Fixture',
  'PIXABAY CONTENT LICENSE CERTIFICATE\nAudio File ID: 248192\nSound Effect ID: 9933',
  'Ordinary text\nAudio File ID: 248192',
];
const requests = [
  { rule: 'presets' }, ...presets.map((preset) => media(preset)), ...licensesCases,
  media(presets[0], '', 'pixabay-248192-cinematic-whoosh.mp3'),
  ...[...legalUrls, ...illegalUrls].map((url) => ({ rule: 'custom', url })),
  ...certs.map((text) => ({ rule: 'certificate', text })), ...pixabayCases,
];

const cwd = fileURLToPath(new URL('../src-tauri/', import.meta.url));
const path = process.platform === 'win32' && process.env.USERPROFILE
  ? `${process.env.USERPROFILE}\\.cargo\\bin;${process.env.PATH}` : process.env.PATH;
const cargoArgs = ['run', '--offline', '--quiet', '--example', 'portal_rules'];
const runner = process.platform === 'win32' ? 'cmd.exe' : 'cargo';
const args = process.platform === 'win32' ? ['/d', '/c', 'cargo', ...cargoArgs] : cargoArgs;
const execution = spawnSync(runner, args, {
  cwd, env: { ...process.env, PATH: path }, input: JSON.stringify(requests), encoding: 'utf8',
  windowsHide: true, maxBuffer: 1024 * 1024,
});
if (execution.error) throw execution.error;
assert.equal(execution.status, 0, execution.stderr);
assert.equal(execution.stderr.trim(), '', 'rule runner must not print warnings');
const results = JSON.parse(execution.stdout);

let cursor = 0;
const sites = results[cursor++];
const siteMedia = results.slice(cursor, cursor += presets.length);
const licenseResults = results.slice(cursor, cursor += licensesCases.length);
const washing = results[cursor++];
const urls = results.slice(cursor, cursor += legalUrls.length + illegalUrls.length);
const certificates = results.slice(cursor, cursor += certs.length);
const languageMedia = results.slice(cursor);

test('Pixabay 英文根、中文及合法语言前缀共用素材编号和内容分类', () => {
  assert.equal(languageMedia.length, pixabayLanguages.length);
  for (const [index, [path, id, kind]] of pixabayLanguages.entries()) {
    const result = languageMedia[index];
    assert.equal(result.source_asset_id, id, path);
    assert.equal(result.content_kind, kind, path);
    assert.equal(result.source_url, id ? pixabayCases[index].page : '', path);
  }
});

test('九站点入口与已有认证站点的实际资产 ID', () => {
  const shortcuts = [
    ['myinstants', 'https://www.myinstants.com/en/index/us/'],
    ['pinterest', 'https://www.pinterest.com/'],
  ];
  assert.deepEqual(sites.map(({ id, url }) => [id, url]), [...presets.map((preset) => preset.slice(0, 2)), ...shortcuts]);
  for (const [index, item] of siteMedia.entries()) {
    assert.equal(item.source_asset_id, presets[index][3], presets[index][0]);
    if (index !== 3 && index !== 6) assert.equal(item.license_status, 'royalty_free');
  }
});

test('Freesound / Openverse：只接受可识别的 CC0、PDM 与 CC-BY', () => {
  assert.deepEqual(licenseResults.map((item) => item.license_status), [...licenses, ...licenses].map((entry) => entry[1]));
});

test('智能洗名保留原平台 ID 与锁定扩展名', () => {
  assert.equal(washing.source_asset_id, '248192');
  assert.equal(washing.stem, 'cinematic-whoosh');
  assert.equal(washing.extension, '.mp3');
});

test('自定义站点只接受合法的 HTTPS', () => {
  assert.deepEqual(urls.slice(0, legalUrls.length).map(({ url }) => url), legalUrls);
  for (const result of urls.slice(legalUrls.length)) assert.ok(result.error);
});

test('Pixabay 证书只接受明确且不冲突的音频编号', () => {
  assert.deepEqual(certificates.slice(0, 2).map(({ id }) => id), ['248192', '9933']);
  for (const result of certificates.slice(2)) assert.ok(result.error);
});
