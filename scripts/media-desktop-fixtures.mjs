// 职责：在调用者新建的 TEMP 夹具内合成并独立探测长路径媒体。
// 输入：显式指定的制样 FFmpeg/FFprobe（不进入受测应用 PATH）。
// 输出：HEVC/AV1 10-bit、带变化包络的 WAV 及编码、路径长度、摘要。
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFile, mkdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { promisify } from 'node:util';
const run = promisify(execFile);
const longName = codec => `验收 ${codec} 10bit - ${'竖屏 Long take A.01-'.repeat(7)}实拍测试片段.final.mp4`;
export const names = [longName('HEVC'), longName('AV1'), '验收 音量包络.wav'];

export async function createSamples(root, encoder, probe) {
  const library = join(root, '媒体验收 库');
  let dir = library;
  while (dir.length < 265) dir = join(dir, '镜头素材 长路径多层子目录 Archive');
  await mkdir(dir, { recursive: true });
  const opt = { cwd: root, timeout: 45000, windowsHide: true, env: { ...process.env } };
  delete opt.env.FFREPORT;
  const samples = [];
  for (const [i, name] of names.entries()) {
    const path = join(dir, name);
    assert(path.length > 260);
    const video = i !== 2;
    if (video) assert(name.slice(0, -4).length >= 135 && / /.test(name) && /\./.test(name.slice(0, -4)) && /-/.test(name));
    const short = video ? `${i}.mp4` : `${i}.wav`;
    const input = video ? 'testsrc2=size=216x384:rate=24' : 'aevalsrc=sin(2*PI*440*t)*(0.5+0.4*sin(2*PI*t)):s=44100';
    const encode = [
      ['-c:v', 'libx265', '-preset', 'ultrafast', '-pix_fmt', 'yuv420p10le', '-x265-params', 'pools=none:frame-threads=1:log-level=error'],
      ['-c:v', 'libaom-av1', '-cpu-used', '8', '-row-mt', '1', '-pix_fmt', 'yuv420p10le'],
      ['-c:a', 'pcm_s16le'],
    ][i];
    // Win32 CreateProcess itself may fail with a >260-unit working directory.
    // The generator writes in the short private root; the application later sees only the long paths.
    await run(encoder, ['-nostdin', '-hide_banner', '-loglevel', 'error', '-f', 'lavfi', '-i', input,
      '-t', '4', '-threads', '2', ...encode, ...(video ? ['-f', 'mp4', '-movflags', '+faststart'] : []), short], opt);
    const { stdout } = await run(probe, ['-v', 'error', '-show_entries', 'stream=codec_name,pix_fmt,width,height:format=format_name,duration:format_tags=major_brand',
      '-of', 'json', short], opt);
    const { streams, format } = JSON.parse(stdout);
    assert.equal(streams.length, 1);
    assert.equal(streams[0].codec_name, ['hevc', 'av1', 'pcm_s16le'][i]);
    if (video) {
      assert.equal(streams[0].pix_fmt, 'yuv420p10le');
      assert.deepEqual([streams[0].width, streams[0].height], [216, 384]);
      assert(format.format_name.split(',').includes('mp4') && /^(?:iso[mg\d]|mp4[12]|av01)$/.test(format.tags.major_brand));
    }
    assert.equal(Number(format.duration), 4);
    await copyFile(join(root, short), path);
    const bytes = await readFile(path);
    assert(bytes.equals(await readFile(join(root, short))));
    samples.push({ name, basenameUnits: name.length, format: format.format_name, brand: format.tags?.major_brand,
      ...streams[0], duration: Number(format.duration), pathUnits: path.length,
      bytes: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') });
  }
  // Mount the leaf directory so all three long absolute paths appear together in the gallery.
  return { library: dir, samples };
}
