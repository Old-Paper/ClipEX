// 职责：在 D65 CIELAB 与显示用 sRGB 之间转换，并提供基础色预设。
// 输入：生成的 LabColor 或 #RRGGBB 字符串。
// 输出：色板显示色与可传入查询的 LAB 坐标。
import type { LabColor } from "../types/generated/LabColor";

const XN = 0.95047;
const ZN = 1.08883;
const DELTA = 6 / 29;
const clamp = (n: number, low = 0, high = 1) => Math.min(high, Math.max(low, n));
const f = (t: number) => t > DELTA ** 3 ? Math.cbrt(t) : t / (3 * DELTA ** 2) + 4 / 29;
const inv = (t: number) => t > DELTA ? t ** 3 : 3 * DELTA ** 2 * (t - 4 / 29);
const linear = (c: number) => c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
const gamma = (c: number) => c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055;

export function labToHex({ l, a, b }: LabColor): string {
  const fy = (l + 16) / 116;
  const x = XN * inv(fy + a / 500);
  const y = inv(fy);
  const z = ZN * inv(fy - b / 200);
  const rgb = [
    3.2404542 * x - 1.5371385 * y - 0.4985314 * z,
    -0.969266 * x + 1.8760108 * y + 0.041556 * z,
    0.0556434 * x - 0.2040259 * y + 1.0572252 * z,
  ];
  return `#${rgb.map((channel) => Math.round(clamp(gamma(channel)) * 255).toString(16).padStart(2, "0")).join("")}`;
}

export function hexToLab(hex: string): LabColor {
  const value = hex.replace(/^#/, "");
  if (!/^[\da-f]{6}$/i.test(value)) throw new RangeError("Expected a six-digit sRGB hex color");
  const [r, g, b] = [0, 2, 4].map((i) => linear(Number.parseInt(value.slice(i, i + 2), 16) / 255));
  const x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / XN);
  const y = f(0.2126729 * r + 0.7151522 * g + 0.072175 * b);
  const z = f((0.0193339 * r + 0.119192 * g + 0.9503041 * b) / ZN);
  return { l: clamp(116 * y - 16, 0, 100), a: clamp(500 * (x - y), -128, 127), b: clamp(200 * (y - z), -128, 127) };
}

export const COLOR_PRESETS = [
  ["红", "#ff0000"], ["橙", "#ff8000"], ["黄", "#ffff00"], ["绿", "#00c853"],
  ["青", "#00dce8"], ["蓝", "#0000ff"], ["紫", "#8537db"], ["粉", "#ff78b3"],
  ["白", "#ffffff"], ["灰", "#808080"], ["棕", "#824a2d"], ["黑", "#000000"],
].map(([label, hex]) => ({ label, hex, lab: hexToLab(hex) }));
