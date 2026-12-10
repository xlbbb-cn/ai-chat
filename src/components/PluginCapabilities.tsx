/**
 * The capability checklist of the IPC policy editor and the capabilities line
 * of the import notice. Both read the bridge's method table
 * (`list_ipc_capabilities`); neither talks to the bus.
 *
 * A method is checked when the policy's allow list grants it — by exact name or
 * by a `prefix.*` entry. Checking appends the exact name; unchecking drops the
 * exact line but keeps a covering prefix (it may grant other names too). The
 * textarea below stays the source of truth: the checklist is a view over it.
 */
import type { MessageKey } from "../i18n";
import { useI18n } from "../i18n";
import type { IpcCapabilityGroup, PluginIpcPolicy } from "../types";

const CATEGORY_LABEL: Record<IpcCapabilityGroup["category"], MessageKey> = {
    bridge: "plugins.capCatBridge",
    chat: "plugins.capCatChat",
    turn: "plugins.capCatTurn",
    workspace: "plugins.capCatWorkspace",
    ui: "plugins.capCatUi",
    config: "plugins.capCatConfig",
    other: "plugins.capCatOther",
};

const LEVEL_LABEL: Record<IpcCapabilityGroup["methods"][number]["level"], MessageKey> = {
    read: "plugins.capLevelRead",
    write: "plugins.capLevelWrite",
    turn: "plugins.capLevelTurn",
    denied: "plugins.capLevelDenied",
};

/** Does `names` grant `method`? Exact or `prefix.*`; mirrors the gate. */
export function grants(names: string[], method: string): boolean {
    return (
        names.includes(method) ||
        names.some((n) => n.endsWith(".*") && method.startsWith(n.slice(0, -1)))
    );
}

export function CapabilityGroup(props: {
    group: IpcCapabilityGroup;
    allow: string;
    turns: boolean;
    onToggle: (name: string, on: boolean) => void;
}) {
    const { t } = useI18n();
    const names = props.allow
        .split("\n")
        .map((l) => l.trim())
        .filter((l) => l.length > 0);
    return (
        <div className="pm-cap-group">
            <span className="pm-cap-cat">{t(CATEGORY_LABEL[props.group.category])}</span>
            {props.group.methods.map((m) => {
                const on = grants(names, m.name);
                return (
                    <label key={m.name} className="pm-cap" title={m.summary}>
                        <input
                            type="checkbox"
                            checked={on}
                            onChange={(e) => props.onToggle(m.name, e.target.checked)}
                        />
                        <code>{m.name}</code>
                        <span className={`pm-cap-level pm-cap-level-${m.level}`}>
                            {t(LEVEL_LABEL[m.level])}
                        </span>
                        {m.level === "turn" && on && !props.turns && (
                            <span className="pm-cap-needs">{t("plugins.capNeedsTurns")}</span>
                        )}
                    </label>
                );
            })}
        </div>
    );
}

/** What the last import can reach — the user never saw a policy prompt, so say it. */
export function ImportedCapabilities(props: {
    policy: PluginIpcPolicy;
    groups: IpcCapabilityGroup[];
}) {
    const { t } = useI18n();
    const parts: string[] = [];
    for (const g of props.groups) {
        const hit = g.methods.filter((m) => grants(props.policy.allow, m.name)).length;
        if (hit > 0) {
            parts.push(
                `${t(CATEGORY_LABEL[g.category])} (${hit})`
            );
        }
    }
    if (props.policy.turns) parts.push(t("plugins.capTurnsOn"));
    if (parts.length === 0) return null;
    return (
        <div className={props.policy.turns ? "pm-caps-import pm-caps-warn" : "pm-caps-import"}>
            {t("plugins.capImported")} {parts.join(" · ")}
        </div>
    );
}
