import { i18n, t } from "../i18n/index.svelte";
import type { ChannelConfig, ChannelMode, ChannelRuntimeState } from "./types";

export function effectiveChannelMode(ch: ChannelConfig): ChannelMode {
  if (ch.mode) return ch.mode;
  return ch.enabled ? "watch_and_chat" : "paused";
}

export function getSubBadgeInfo(runtime: ChannelRuntimeState | undefined): {
  isSubscribed: boolean;
  label: string;
  tooltip: string;
} {
  const isSubscribed = runtime?.is_subscribed ?? false;
  const subTier = runtime?.sub_tier ?? null;
  if (!isSubscribed) {
    return { isSubscribed: false, label: "", tooltip: "" };
  }
  const rawMult = subTier === 3 ? "2.0" : subTier === 2 ? "1.4" : "1.2";
  const mult = i18n.lang === "fr" ? rawMult.replace(".", ",") : rawMult;
  const label =
    subTier !== null
      ? t("channel.badge.sub_tier", { tier: subTier })
      : t("channel.badge.sub");
  const tooltip =
    subTier !== null
      ? t("channel.badge.sub_tier_tip", { tier: subTier, mult })
      : t("channel.badge.sub_tip", { mult });
  return { isSubscribed: true, label, tooltip };
}

export function getHourlyPointsEstimate(
  runtime: ChannelRuntimeState | undefined,
  autoClaimBonusChests: boolean,
): { total: number; passive: number; chests: number; tooltip: string } {
  const isSubscribed = runtime?.is_subscribed ?? false;
  const subTier = runtime?.sub_tier ?? null;

  const passive = !isSubscribed
    ? 120
    : subTier === 3
      ? 240
      : subTier === 2
        ? 168
        : 144;

  const chests = !autoClaimBonusChests
    ? 0
    : !isSubscribed
      ? 200
      : subTier === 3
        ? 400
        : subTier === 2
          ? 280
          : 240;

  const total = passive + chests;
  const tooltip = autoClaimBonusChests
    ? t("channel.rate.tooltip_full", { passive, chests })
    : t("channel.rate.tooltip_watch_only", { passive });

  return { total, passive, chests, tooltip };
}
