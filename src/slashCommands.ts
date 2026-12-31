/**
 * Built-in slash commands in the composer.
 *
 * A built-in command is its own trigger, never a skill: `/name` typed as the
 * whole draft (and sent) runs the command instead of sending a message, and
 * the `/` popup lists built-in commands ahead of the workspace skills. When a
 * skill happens to share a built-in command's name, **the built-in wins** — the
 * popup shows only the command row, the name is never collected as a skill
 * token (`skillTokensIn` ignores it) and the draft never travels as a skill
 * mention.
 *
 * Built-in commands are the way built-in features are triggered from now on
 * (no composer toolbar button): the first two are the per-conversation modes —
 * `/plan` toggles plan mode, `/research` toggles research mode.
 */
import { scoreSkillOption } from "./slashMention";
import type { SkillMentionOption } from "./slashMention";
import type { MessageKey } from "./i18n";

/** The built-in commands that exist today. */
export type BuiltinSlashCommandName = "plan" | "research";

export interface BuiltinSlashCommand {
  name: BuiltinSlashCommandName;
  /** i18n key of the one-line description the popup shows. */
  descriptionKey: MessageKey;
}

export const BUILTIN_SLASH_COMMANDS: readonly BuiltinSlashCommand[] = [
  { name: "plan", descriptionKey: "app.planMode.commandDescription" },
  { name: "research", descriptionKey: "app.researchMode.commandDescription" },
];

/** The built-in command named `name` (case-insensitive), or undefined. */
export function builtinSlashCommand(name: string): BuiltinSlashCommand | undefined {
  const lower = name.trim().toLowerCase();
  return BUILTIN_SLASH_COMMANDS.find((command) => command.name === lower);
}

/** Whether `name` is a built-in command (so a skill of that name is shadowed). */
export function isBuiltinCommandName(name: string): boolean {
  return builtinSlashCommand(name) !== undefined;
}

/**
 * The built-in command whose token is the whole of `text` — `/plan` alone (a
 * full-width slash works too, as does trailing whitespace), never `/plan …`
 * with prose around it.
 */
export function builtinSlashCommandOf(text: string): BuiltinSlashCommand | null {
  const match = /^[/／]([A-Za-z][\w-]*)\s*$/u.exec(text.trim());
  if (!match) return null;
  return builtinSlashCommand(match[1]) ?? null;
}

/**
 * The `/` popup rows of the built-in commands that match `query`, in command
 * order — the ones that go ahead of the (non-shadowed) skills.
 */
export function builtinSlashOptions(
  query: string,
  t: (key: MessageKey) => string,
): SkillMentionOption[] {
  const options: SkillMentionOption[] = [];
  for (const command of BUILTIN_SLASH_COMMANDS) {
    const option = {
      name: command.name,
      description: t(command.descriptionKey),
    };
    if (scoreSkillOption(option, query) === null) continue;
    options.push(option);
  }
  return options;
}
