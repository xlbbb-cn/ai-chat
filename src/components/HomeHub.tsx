/**
 * Starter prompts on the empty chat.
 *
 * Two cards, never more: the empty screen already carries the face, the
 * rotating tip and the ambient field, and a wall of suggestions would turn the
 * first thing the user sees into a menu. Each card is a shorthand for a prompt
 * the assistant is actually built for, and picking one only PRE-FILLS the
 * composer — it never sends. The text lands in the field the user is about to
 * edit, so a starter cannot start a turn by itself.
 *
 * The second card is chosen at render time from what this workspace can really
 * do (self-evolution on, MCP nodes connected, timers available). A card that
 * would resolve to nothing is never shown.
 */
import { FontAwesomeIcon } from "@fortawesome/react-fontawesome";
import {
  faMagnifyingGlass,
  faPlug,
  faStopwatch,
  faWandMagicSparkles,
} from "../icons";
import type { IconDefinition } from "../icons";
import { useI18n } from "../i18n";
import "./HomeHub.css";

interface HubCard {
  id: string;
  icon: IconDefinition;
  title: string;
  description: string;
  prompt: string;
}

export interface HomeHubProps {
  /** Self-evolution mode is on, so distilling a workflow into a skill is real. */
  selfEvolution: boolean;
  /** Connected MCP servers — a cross-environment card needs at least one. */
  mcpCount: number;
  /** Pre-fill the composer; focus and caret placement are the caller's job. */
  onPick: (prompt: string) => void;
}

export function HomeHub({ selfEvolution, mcpCount, onPick }: HomeHubProps) {
  const { t } = useI18n();

  // Ordered by how much of the app each one exercises. The first is always
  // available; the second is the first capability this workspace can honour.
  const candidates: (HubCard | null)[] = [
    {
      id: "workspace",
      icon: faMagnifyingGlass,
      title: t("app.hub.workspaceTitle"),
      description: t("app.hub.workspaceDesc"),
      prompt: t("app.hub.workspacePrompt"),
    },
    selfEvolution
      ? {
          id: "evolve",
          icon: faWandMagicSparkles,
          title: t("app.hub.evolveTitle"),
          description: t("app.hub.evolveDesc"),
          prompt: t("app.hub.evolvePrompt"),
        }
      : null,
    mcpCount > 0
      ? {
          id: "mcp",
          icon: faPlug,
          title: t("app.hub.mcpTitle"),
          description: t("app.hub.mcpDesc"),
          prompt: t("app.hub.mcpPrompt"),
        }
      : null,
    {
      id: "timers",
      icon: faStopwatch,
      title: t("app.hub.timersTitle"),
      description: t("app.hub.timersDesc"),
      prompt: t("app.hub.timersPrompt"),
    },
  ];

  const cards = candidates.filter((card): card is HubCard => card !== null).slice(0, 2);

  return (
    <div className="home-hub">
      <div className="home-hub-cards">
        {cards.map((card) => (
          <button
            key={card.id}
            type="button"
            className="home-hub-card"
            onClick={() => onPick(card.prompt)}
          >
            <FontAwesomeIcon
              icon={card.icon}
              className="home-hub-card-glyph"
              aria-hidden="true"
            />
            <span className="home-hub-card-text">
              <span className="home-hub-card-title">{card.title}</span>
              <span className="home-hub-card-desc">{card.description}</span>
            </span>
          </button>
        ))}
      </div>
    </div>
  );
}
