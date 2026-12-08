import type {
  ResolvedLanguage,
  WebhookEmbedFieldTemplate,
  WebhookEventTemplate,
  WebhookEventType,
  WebhookLanguage,
} from "./types";

export const SAMPLE_AVATAR_URL =
  "https://static-cdn.jtvnw.net/user-default-pictures-uv/cdd517fe-def4-11e9-948e-784f43822e80-profile_image-70x70.png";

export function resolveWebhookLang(
  whLang: WebhookLanguage,
  appLang: ResolvedLanguage,
): ResolvedLanguage {
  if (whLang === "en") return "en";
  if (whLang === "fr") return "fr";
  return appLang;
}

function f(name: string, value: string, inline = true): WebhookEmbedFieldTemplate {
  return { name, value, inline };
}

export function cloneTemplate(tpl: WebhookEventTemplate): WebhookEventTemplate {
  return {
    ...tpl,
    embed_fields: tpl.embed_fields.map((fld) => ({ ...fld })),
  };
}

export function defaultEventTemplate(
  eventType: WebhookEventType,
  lang: ResolvedLanguage,
): WebhookEventTemplate {
  const isFr = lang === "fr";
  switch (eventType) {
    case "giveaway_detected":
      return isFr
        ? {
            content_template:
              "{mention} Giveaway actif sur **{channel}** — tape `{keyword}` dans le chat !",
            use_embed: true,
            embed_title: "Giveaway détecté — {channel}",
            embed_url_enabled: true,
            embed_description: "{title}",
            embed_color: "#9146FF",
            embed_show_author: true,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Commande", "`{keyword}`"),
              f("Fiabilité", "{confidence}"),
              f("Jeu", "{game}"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template:
              "{mention} Giveaway active on **{channel}** — type `{keyword}` in chat!",
            use_embed: true,
            embed_title: "Giveaway Detected — {channel}",
            embed_url_enabled: true,
            embed_description: "{title}",
            embed_color: "#9146FF",
            embed_show_author: true,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Command", "`{keyword}`"),
              f("Confidence", "{confidence}"),
              f("Game", "{game}"),
              f("Time", "{timestamp}"),
            ],
          };

    case "giveaway_joined":
      return isFr
        ? {
            content_template:
              "{mention} Participation au giveaway sur **{channel}** avec `{keyword}` !",
            use_embed: true,
            embed_title: "Participation au giveaway — {channel}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Commande", "`{keyword}`"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template:
              "{mention} Entered giveaway on **{channel}** with `{keyword}`!",
            use_embed: true,
            embed_title: "Giveaway Entered — {channel}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Command", "`{keyword}`"),
              f("Time", "{timestamp}"),
            ],
          };

    case "giveaway_won":
      return isFr
        ? {
            content_template:
              "{mention} Gain de giveaway détecté sur **{channel}** !",
            use_embed: true,
            embed_title: "Giveaway gagné — {channel}",
            embed_url_enabled: true,
            embed_description: "{message}",
            embed_color: "#F59E0B",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Annoncé par", "{author}"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template:
              "{mention} Giveaway win detected on **{channel}**!",
            use_embed: true,
            embed_title: "Giveaway Won — {channel}",
            embed_url_enabled: true,
            embed_description: "{message}",
            embed_color: "#F59E0B",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Announced by", "{author}"),
              f("Time", "{timestamp}"),
            ],
          };

    case "drop_claimed":
      return isFr
        ? {
            content_template: "{mention} Drop réclamé : **{drop_name}** !",
            use_embed: true,
            embed_title: "Drop réclamé — {drop_name}",
            embed_url_enabled: true,
            embed_description: "Campagne : {campaign_name}",
            embed_color: "#10B981",
            embed_show_author: false,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Récompense", "{drop_name}"),
              f("Jeu", "{game}"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template: "{mention} Drop claimed: **{drop_name}**!",
            use_embed: true,
            embed_title: "Drop Claimed — {drop_name}",
            embed_url_enabled: true,
            embed_description: "Campaign: {campaign_name}",
            embed_color: "#10B981",
            embed_show_author: false,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Reward", "{drop_name}"),
              f("Game", "{game}"),
              f("Time", "{timestamp}"),
            ],
          };

    case "bonus_chest_claimed":
      return isFr
        ? {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "Coffre bonus réclamé — {channel}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Points", "{points}"),
              f("Solde", "{total_points}"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "Bonus Chest Claimed — {channel}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Points", "{points}"),
              f("Balance", "{total_points}"),
              f("Time", "{timestamp}"),
            ],
          };

    case "watch_streak":
      return isFr
        ? {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "Watch Streak validée — {channel}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Points", "{points}"),
              f("Solde", "{total_points}"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "Watch Streak Validated — {channel}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Points", "{points}"),
              f("Balance", "{total_points}"),
              f("Time", "{timestamp}"),
            ],
          };

    case "raid_joined":
      return isFr
        ? {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "Raid rejoint — {raid_target}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Cible du raid", "{raid_target}"),
              f("Points", "{points}"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "Raid Joined — {raid_target}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Raid Target", "{raid_target}"),
              f("Points", "{points}"),
              f("Time", "{timestamp}"),
            ],
          };

    case "moment_claimed":
      return isFr
        ? {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "Moment réclamé — {channel}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Chaîne", "{channel}"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "Moment Claimed — {channel}",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#10B981",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Channel", "{channel}"),
              f("Time", "{timestamp}"),
            ],
          };

    case "channel_online":
      return isFr
        ? {
            content_template: "{mention} **{channel}** vient de passer en direct !",
            use_embed: true,
            embed_title: "{channel} est en direct",
            embed_url_enabled: true,
            embed_description: "{title}",
            embed_color: "#3B82F6",
            embed_show_author: true,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Jeu", "{game}"),
              f("Viewers", "{viewers}"),
              f("Début", "{timestamp}"),
            ],
          }
        : {
            content_template: "{mention} **{channel}** is now live!",
            use_embed: true,
            embed_title: "{channel} is Live",
            embed_url_enabled: true,
            embed_description: "{title}",
            embed_color: "#3B82F6",
            embed_show_author: true,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Game", "{game}"),
              f("Viewers", "{viewers}"),
              f("Started", "{timestamp}"),
            ],
          };

    case "channel_offline":
      return isFr
        ? {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "{channel} est passé hors ligne",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#64748B",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [f("Heure", "{timestamp}")],
          }
        : {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "{channel} went Offline",
            embed_url_enabled: true,
            embed_description: "",
            embed_color: "#64748B",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [f("Time", "{timestamp}")],
          };

    case "chat_mention":
      return isFr
        ? {
            content_template: "{mention} Mentionné par **{author}** sur **{channel}**",
            use_embed: true,
            embed_title: "Mention dans le chat — {channel}",
            embed_url_enabled: true,
            embed_description: "{message}",
            embed_color: "#F59E0B",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Auteur", "{author}"),
              f("Heure", "{timestamp}"),
            ],
          }
        : {
            content_template: "{mention} Mentioned by **{author}** on **{channel}**",
            use_embed: true,
            embed_title: "Chat Mention — {channel}",
            embed_url_enabled: true,
            embed_description: "{message}",
            embed_color: "#F59E0B",
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [
              f("Author", "{author}"),
              f("Time", "{timestamp}"),
            ],
          };

    case "system_alert":
      return isFr
        ? {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "{title}",
            embed_url_enabled: true,
            embed_description: "{message}",
            embed_color: "#EF4444",
            embed_show_author: false,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [f("Heure", "{timestamp}")],
          }
        : {
            content_template: "{mention}",
            use_embed: true,
            embed_title: "{title}",
            embed_url_enabled: true,
            embed_description: "{message}",
            embed_color: "#EF4444",
            embed_show_author: false,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}",
            embed_timestamp: true,
            embed_fields: [f("Time", "{timestamp}")],
          };
  }
}

export const COMMON_VARIABLES = [
  "{mention}",
  "{channel}",
  "{channel_url}",
  "{game}",
  "{title}",
  "{viewers}",
  "{source}",
  "{timestamp}",
  "{avatar_url}",
];

export function getEventSpecificVariables(eventType: WebhookEventType): string[] {
  switch (eventType) {
    case "giveaway_detected":
      return ["{keyword}", "{confidence}", "{author}", "{message}"];
    case "giveaway_joined":
      return ["{keyword}"];
    case "giveaway_won":
      return ["{author}", "{message}"];
    case "drop_claimed":
      return ["{drop_name}", "{campaign_name}"];
    case "bonus_chest_claimed":
    case "watch_streak":
      return ["{points}", "{total_points}"];
    case "raid_joined":
      return ["{points}", "{total_points}", "{raid_target}"];
    case "chat_mention":
      return ["{author}", "{message}"];
    case "system_alert":
      return ["{message}"];
    default:
      return [];
  }
}

export function formatMentionPreview(raw: string | null): string {
  const s = (raw ?? "").trim();
  if (!s) return "";
  const parts: string[] = [];
  for (const piece of s.split(/[,;\s]+/)) {
    const p = piece.trim();
    if (!p) continue;
    const low = p.toLowerCase();
    if (low === "@here" || low === "@everyone") {
      parts.push(low);
    } else if (/^<@&\d+>$/.test(p) || /^\d{15,}$/.test(p)) {
      parts.push("@Role");
    } else if (/^<@!?\d+>$/.test(p) || /^user:\d+$/i.test(p)) {
      parts.push("@User");
    }
  }
  return parts.join(" ");
}

export function buildPreviewVariables(
  eventType: WebhookEventType,
  mentionPreview: string,
  lang: ResolvedLanguage,
): Record<string, string> {
  const isFr = lang === "fr";
  return {
    "{mention}": mentionPreview,
    "{channel}": "twitch_streamer",
    "{channel_url}": "https://twitch.tv/twitch_streamer",
    "{avatar_url}": SAMPLE_AVATAR_URL,
    "{game}": "Sea of Thieves",
    "{title}":
      eventType === "system_alert"
        ? isFr
          ? "Session Twitch expirée"
          : "Twitch session expired"
        : "Drops Enabled! Community Event & Giveaways",
    "{viewers}": "1,420",
    "{source}":
      eventType === "system_alert"
        ? "System"
        : isFr
          ? "Chaîne principale"
          : "Main channel",
    "{timestamp}": isFr ? "à l'instant" : "just now",
    "{keyword}": "!giveaway",
    "{confidence}": isFr ? "Annonce Mod/Bot" : "Mod/Bot announcement",
    "{author}":
      eventType === "chat_mention" || eventType === "giveaway_won"
        ? "StreamElements"
        : "Nightbot",
    "{message}":
      eventType === "system_alert"
        ? isFr
          ? "Reconnecte ton compte Twitch dans TwitchViewer."
          : "Please sign in again in TwitchViewer."
        : "Congrats @YourUsername, you won the giveaway!",
    "{points}":
      eventType === "watch_streak"
        ? "+350 pts"
        : eventType === "raid_joined"
          ? "+250 pts"
          : "+50 pts",
    "{total_points}": "12,450 pts",
    "{raid_target}": "twitch_streamer",
    "{drop_name}": "Obsidian Capstan",
    "{campaign_name}": "Season Community Drops",
  };
}

export function renderPreviewText(
  template: string,
  vars: Record<string, string>,
): string {
  let out = template;
  for (const [k, v] of Object.entries(vars)) {
    if (out.includes(k)) {
      out = out.replaceAll(k, v);
    }
  }
  return out
    .split("\n")
    .map((line) => line.trim().replace(/ {2,}/g, " "))
    .filter((line) => line.length > 0)
    .join("\n");
}
