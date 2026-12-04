// 职责：按 Git 索引与待审文件核验物理行数，不把发行侧车写入历史。
// 输入：仓库根目录下的已跟踪文件和未忽略的新文件。
// 输出：最长文本、扫描数量；有超长文件、失踪文件或侧车则退出失败。
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

const files = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], {
  encoding: 'utf8', maxBuffer: 16 * 1024 * 1024,
}).split('\0').filter(Boolean);
const locks = new Set(['package-lock.json', 'src-tauri/Cargo.lock']);
const results = [];
for (const path of files) {
  if (/(^|\/)(ffmpeg|ffprobe)(-[^/]*)?\.exe$/i.test(path)) throw Error(`禁止提交侧车: ${path}`);
  if (locks.has(path)) continue;
  const data = readFileSync(path);
  if (data.includes(0)) continue; // 图标、截图等非文本资产
  const lines = data.toString('utf8').match(/[^\r\n]*(?:\r\n|\r|\n)|[^\r\n]+$/g)?.length ?? 0;
  results.push({ path, lines });
}
results.sort((a, b) => b.lines - a.lines || a.path.localeCompare(b.path));
const violations = results.filter(file => file.lines > 300);
console.log(JSON.stringify({ files: files.length, texts: results.length, longest: results[0], violations }, null, 2));
if (violations.length) process.exitCode = 1;
