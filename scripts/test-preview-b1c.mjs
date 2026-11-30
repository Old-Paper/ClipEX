// 职责：回归纯音轨容器、封面白名单和脱敏的媒体错误文案。
// 输入：生产会话展示函数以及合成的探测会话和 IPC 拒绝值。
// 输出：Node 内置测试结果，不依赖平台媒体解码器或真实素材。
import assert from "node:assert/strict";
import test from "node:test";
import { needsVideoSession, videoPreviewError, videoSessionPresentation } from "../src/preview/videoSession.ts";

const png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a5t8AAAAASUVORK5CYII=";
const transcodeError = { code: "video_transcode_failed", message: "预览转码失败（编码：opus/无视频）" };
const session = {
  route: "direct",
  url: "",
  native_path: null,
  duration_ms: 10000,
  start_sec: 0,
  audio_only: true,
  cover_data_url: png,
  transcode_error: null,
};

test("only videos and M4A use container negotiation; regular audio keeps the waveform path", () => {
  assert.equal(needsVideoSession({ media_type: "video", ext: "mp4" }), true);
  assert.equal(needsVideoSession({ media_type: "audio", ext: "M4A" }), true);
  assert.equal(needsVideoSession({ media_type: "audio", ext: "wav" }), false);
  assert.equal(needsVideoSession({ media_type: "image", ext: "m4a" }), false);
});

test("direct, remux and live audio containers all use the audio slot and verified cover", () => {
  for (const route of ["direct", "remux_cache", "live_stream"]) {
    const stage = videoSessionPresentation({ ...session, route, start_sec: 3, transcode_error: transcodeError });
    assert.equal(stage.slot, "audio");
    assert.equal(stage.audioOnly, true);
    assert.equal(stage.cover, png);
    assert.deepEqual(stage.timeline, route === "live_stream" ? { durationMs: 10000, startSec: 3 } : null);
    assert.deepEqual(stage.streamError, route === "live_stream" ? transcodeError : null);
  }
});

test("non-audio sessions ignore attached covers; absent or non-PNG covers fall back to an icon", () => {
  const stage = videoSessionPresentation({ ...session, duration_ms: 1000, audio_only: false });
  assert.equal(stage.slot, "video");
  assert.equal(stage.cover, null);
  for (const cover_data_url of [null, "https://example.test/cover.png", "data:image/svg+xml;base64,AAAA",
    "data:image/png;base64,", "data:image/png;base64,A===", "data:image/png;base64,AAAA\nAAA",
    `data:image/png;base64,${"A".repeat(512 * 1024 + 4)}`]) {
    assert.equal(videoSessionPresentation({ ...session, cover_data_url }).cover, null);
  }
});

test("known error codes use Chinese text and keep validated codec context only", () => {
  const privateMessage = "C:\\private\\path.mov";
  assert.deepEqual(videoPreviewError({ code: "video_source_missing", message: privateMessage }), {
    code: "video_source_missing", message: "原文件不存在或已被移动",
  });
  assert.deepEqual(videoPreviewError({ code: "video_source_damaged", message: privateMessage }), {
    code: "video_source_damaged", message: "文件已损坏或为空（0 字节），无法预览",
  });
  assert.deepEqual(videoPreviewError(transcodeError), transcodeError);
  assert.equal(videoPreviewError({ ...transcodeError, message: "预览转码失败（编码：prores/yuv444p10le）" }).message,
    "预览转码失败（编码：prores/yuv444p10le）");
  assert.deepEqual(videoPreviewError({ ...transcodeError, message: `预览转码失败（编码：${privateMessage}/未知）` }), {
    code: "video_transcode_failed", message: "预览转码失败（编码：未知/未知）",
  });
  for (const error of [new Error(privateMessage), { code: "unexpected", message: privateMessage }, privateMessage]) {
    assert.deepEqual(videoPreviewError(error), { code: "video_preview_unavailable", message: "无法准备媒体预览" });
  }
});
