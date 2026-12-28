/**
 * What the composer's status bar states — the choices the next send (or the
 * continuing conversation) runs with, read off the same rules as the send path
 * so the bar can never promise a folder, a role or a skill the turn would not
 * carry:
 *
 * - `#folder`: while the transcript has no assistant row, the draft's anchored
 *   `#token`; otherwise — and as fallback — the folder the first send pinned
 *   (`pinnedSubWorkspace`);
 * - `+agent`: while the transcript has no assistant row, the accepted agents
 *   whose `+token` the draft still carries; after that the roles frozen into
 *   the session by the first send, because the draft's tokens no longer travel;
 * - `/skill`: the known skill names the draft invokes, read with
 *   `skillTokensIn`, so `/usr/bin` and `1/2` stay prose.
 *
 * DOM-free, so it is unit-tested in `src/composerStatus.test.ts`.
 */
import { hasAgentToken } from "./agentMention";
import { skillTokensIn } from "./slashMention";
import { firstSubWorkspaceToken } from "./subWorkspaceMention";
import type { EmbeddedRole } from "./types";

export interface ComposerContextInput {
  /** The composer's draft text. */
  draft: string;
  /** The folder the conversation is pinned to (`pinnedSubWorkspace`); `""` for none. */
  pinnedSubWorkspace: string;
  /** Agents whose `+token` was accepted into this composer. */
  embeddedAgents: ReadonlyArray<{ name: string; token: string }>;
  /** Roles the conversation's first send froze into the session. */
  sessionRoles: ReadonlyArray<Pick<EmbeddedRole, "id" | "name">>;
  /** Whether the transcript already has an assistant row (the roles are frozen). */
  hasReply: boolean;
  /** Skill names known in the workspace. */
  knownSkills: Iterable<string>;
}

export interface ComposerContextValues {
  subWorkspace?: string;
  roles: string[];
  skills: string[];
}

export function composerContextValues({
  draft,
  pinnedSubWorkspace,
  embeddedAgents,
  sessionRoles,
  hasReply,
  knownSkills,
}: ComposerContextInput): ComposerContextValues {
  // The same "no assistant row" test the send path uses: a first message that
  // failed before the snapshot was written still travels with the draft's
  // tokens, so the bar keeps stating them until a reply exists.
  const draftScope = hasReply ? "" : firstSubWorkspaceToken(draft);
  const scope = draftScope || pinnedSubWorkspace;
  const roles = hasReply
    ? sessionRoles.map((role) => role.name || role.id)
    : embeddedAgents
        .filter((agent) => hasAgentToken(draft, agent.token))
        .map((agent) => agent.name);
  return {
    subWorkspace: scope || undefined,
    roles,
    skills: skillTokensIn(draft, knownSkills),
  };
}

/** Whether the values give the status bar anything to state at all. */
export function hasComposerContext(values: ComposerContextValues): boolean {
  return (
    Boolean(values.subWorkspace) ||
    values.roles.length > 0 ||
    values.skills.length > 0
  );
}
