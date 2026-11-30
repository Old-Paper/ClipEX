// 职责：显示唯一的生效授权徽章，并折叠呈现可手选的基础授权状态。
// 输入：后端生效规则、已保存的手动状态及保存回调。
// 输出：可用键盘操作的徽章菜单；证书升级档仅显示说明，不可手选。
import { useId, useRef, useState } from "react";
import { BadgeCheck, BadgeDollarSign, Ban, CircleHelp, ShieldCheck, UserRoundCheck } from "lucide-react";
import type { ManualLicenseStatus } from "../types/generated/ManualLicenseStatus";
import type { RightsRule } from "../types/generated/RightsRule";

const BADGES = {
  pixabay_certified: { icon: BadgeCheck, color: "border-emerald-400/55 bg-emerald-700 text-emerald-50" },
  free_commercial: { icon: ShieldCheck, color: "border-emerald-400/40 bg-emerald-500/15 text-emerald-200" },
  attribution_commercial: { icon: UserRoundCheck, color: "border-amber-400/40 bg-amber-500/15 text-amber-200" },
  paid_commercial: { icon: BadgeDollarSign, color: "border-sky-400/40 bg-sky-500/15 text-sky-200" },
  non_commercial: { icon: Ban, color: "border-rose-400/40 bg-rose-500/15 text-rose-200" },
  unverified: { icon: CircleHelp, color: "border-zinc-400/40 bg-zinc-500/15 text-zinc-200" },
} satisfies Record<RightsRule["effective_badge"], { icon: typeof BadgeCheck; color: string }>;

const OPTIONS: readonly { value: ManualLicenseStatus; label: string }[] = [
  { value: "royalty_free", label: "免费可商用" },
  { value: "attribution_required", label: "署名可商用" },
  { value: "paid_commercial", label: "付费可商用" },
  { value: "non_commercial", label: "不可商用" },
  { value: "unknown", label: "待核实" },
];

export function RightsStatusMenu({ rule, manualStatus, onChoose }: {
  rule: RightsRule;
  manualStatus: ManualLicenseStatus;
  onChoose: (status: ManualLicenseStatus) => void;
}) {
  const [open, setOpen] = useState(false);
  const listId = useId();
  const toggle = useRef<HTMLButtonElement>(null);
  const { icon: Icon, color } = BADGES[rule.effective_badge];

  function closeAndFocus() {
    setOpen(false);
    toggle.current?.focus();
  }

  return (
    <div
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
      }}
      onKeyDown={(event) => {
        if (open && event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          closeAndFocus();
        }
      }}
    >
      <button
        ref={toggle} type="button" data-testid="rights-status-menu" data-effective-badge={rule.effective_badge}
        aria-expanded={open} aria-controls={listId} onClick={() => setOpen(!open)}
        className={`inline-flex min-h-7 items-center gap-1.5 rounded-full border px-2 font-medium hover:brightness-125 ${color}`}
      >
        <Icon size={13} aria-hidden="true" />
        {rule.effective_label}
        <span aria-hidden="true">▾</span>
      </button>
      <div id={listId} hidden={!open} role="group" aria-label="基础授权状态" className="mt-1 rounded border border-white/[0.09] bg-black/20 p-1">
        {OPTIONS.map(({ value, label }) => (
          <button
            key={value} type="button" data-testid={`rights-status-${value}`} aria-pressed={manualStatus === value}
            className="block min-h-7 w-full rounded px-2 text-left hover:bg-white/[0.09] aria-pressed:bg-white/[0.07]"
            onClick={() => {
              onChoose(value);
              closeAndFocus();
            }}
          >
            {label}
          </button>
        ))}
        <p className="mt-1 border-t border-white/[0.08] px-2 pt-1 text-zinc-400" data-testid="rights-certificate-auto">
          「Pixabay 证书商用」由系统识别证书后自动生效，不能手动选择。
        </p>
      </div>
    </div>
  );
}
