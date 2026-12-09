/**
 * One field of a plugin's generated settings page.
 *
 * The control comes from the field's *kind* first and its `presentation:` hint
 * second, so a schema that says nothing still gets the right editor and a
 * schema that wants a slider only has to say so. Every control is a shared
 * primitive — `.toggle-switch`, `components/Dropdown.tsx`, `.text-btn`,
 * `.inline-edit-btn` — because a plugin page is an app surface, not a plugin's
 * own design.
 *
 * Validation is live and local (`src/pluginForm.ts` mirrors the Rust rules), so
 * an out-of-range number is a sentence under the box instead of a round trip
 * that clears every other field's error.
 */
import { useEffect, useId, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { Dropdown } from "./Dropdown";
import {
    FontAwesomeIcon,
    faArrowUpRightFromSquare,
    faEye,
    faEyeSlash,
    faFolderOpen,
    faPlus,
    faRotateLeft,
    faWandMagicSparkles,
    faXmark,
} from "../icons";
import { useI18n } from "../i18n";
import {
    colorInputValue,
    keyValueObject,
    listOf,
    pairsOf,
    prettyJson,
    type FieldIssue,
    type KeyValuePair,
} from "../pluginForm";
import type { PluginConfigField } from "../types";

type Translate = ReturnType<typeof useI18n>["t"];

/** How many options still read as one segmented control instead of a popup. */
const SEGMENT_LIMIT = 3;

/** `C:\…`, `\\server\…` or `/…`: only an absolute path can be revealed. */
function isAbsolutePath(text: string): boolean {
    return /^(?:[A-Za-z]:[\\/]|\\\\|\/)/.test(text.trim());
}

export interface PluginFieldProps {
    field: PluginConfigField;
    value: unknown;
    /** Message the backend returned for this field, if any. */
    error?: string;
    /** Live client-side issue, if any. */
    issue?: FieldIssue | null;
    onChange: (key: string, value: unknown) => void;
    /** Installs the schema default; omitted when there is nothing to install. */
    onReset?: () => void;
}

export function PluginField({
    field,
    value,
    error,
    issue,
    onChange,
    onReset,
}: PluginFieldProps) {
    const { t } = useI18n();
    const generated = useId();
    const id = `pm-${field.key}-${generated}`;
    const message = error ?? (issue ? issueText(issue, t) : null);
    const label = field.title || field.key;
    const invalid = Boolean(error || issue);
    const describedBy = message ? `${id}-error` : undefined;

    /** A boolean row reads label-left / switch-right, like a Settings row. */
    if (field.type === "boolean") {
        return (
            <div
                className={`pm-field pm-field-switch ${invalid ? "pm-field-error" : ""}`}
                data-field-key={field.key}
            >
                <div className="pm-switch-row">
                    <label className="pm-field-label" htmlFor={id}>
                        {label}
                        {field.required && <span className="pm-required">*</span>}
                    </label>
                    <div className="pm-field-tools">
                        {onReset && <ResetButton onReset={onReset} t={t} />}
                        <label className="toggle-switch">
                            <input
                                id={id}
                                type="checkbox"
                                checked={value === true}
                                aria-describedby={describedBy}
                                onChange={(event) =>
                                    onChange(field.key, event.target.checked)
                                }
                            />
                            <span className="toggle-switch-slider" />
                        </label>
                    </div>
                </div>
                {field.description && <p className="pm-hint">{field.description}</p>}
                <FieldMessage id={`${id}-error`} message={message} />
            </div>
        );
    }

    return (
        <div
            className={`pm-field ${invalid ? "pm-field-error" : ""}`}
            data-field-key={field.key}
        >
            <div className="pm-field-head">
                <label className="pm-field-label" htmlFor={id}>
                    {label}
                    {field.required && <span className="pm-required">*</span>}
                    {field.unit && !unitInsideField(field) && (
                        <span className="pm-unit">{field.unit}</span>
                    )}
                </label>
                {onReset && (
                    <div className="pm-field-tools">
                        <ResetButton onReset={onReset} t={t} />
                    </div>
                )}
            </div>
            {field.description && <p className="pm-hint">{field.description}</p>}
            <FieldControl
                field={field}
                value={value}
                id={id}
                label={label}
                invalid={invalid}
                describedBy={describedBy}
                onChange={onChange}
            />
            <FieldMessage id={`${id}-error`} message={message} />
        </div>
    );
}

function FieldMessage({ id, message }: { id: string; message: string | null }) {
    if (!message) return null;
    return (
        <span className="pm-field-error-text" id={id} role="alert">
            {message}
        </span>
    );
}

function ResetButton({ onReset, t }: { onReset: () => void; t: Translate }) {
    return (
        <button
            type="button"
            className="pm-icon-btn pm-field-reset"
            onClick={onReset}
            title={t("plugins.field.reset")}
            aria-label={t("plugins.field.reset")}
        >
            <FontAwesomeIcon icon={faRotateLeft} />
        </button>
    );
}

/** A number's unit rides inside the box, where it reads with the value. */
function unitInsideField(field: PluginConfigField): boolean {
    return (
        Boolean(field.unit) && (field.type === "number" || field.type === "integer")
    );
}

function issueText(issue: FieldIssue, t: Translate): string {
    switch (issue.code) {
        case "min":
            return t("plugins.issue.min", { min: issue.min ?? 0 });
        case "max":
            return t("plugins.issue.max", { max: issue.max ?? 0 });
        case "maxLength":
            return t("plugins.issue.maxLength", { limit: issue.limit ?? 0 });
        case "maxItems":
            return t("plugins.issue.maxItems", { limit: issue.limit ?? 0 });
        case "number":
            return t("plugins.issue.number");
        case "integer":
            return t("plugins.issue.integer");
        case "option":
            return t("plugins.issue.option");
        case "json":
            return t("plugins.issue.json");
        case "url":
            return t("plugins.issue.url");
        case "color":
            return t("plugins.issue.color");
        case "duplicateKey":
            return t("plugins.issue.duplicateKey");
        default:
            return t("plugins.issue.required");
    }
}

interface ControlProps {
    field: PluginConfigField;
    value: unknown;
    id: string;
    label: string;
    invalid: boolean;
    describedBy: string | undefined;
    onChange: (key: string, value: unknown) => void;
}

function FieldControl({
    field,
    value,
    id,
    label,
    invalid,
    describedBy,
    onChange,
}: ControlProps) {
    const { t } = useI18n();

    switch (field.type) {
        case "enum":
            // A handful of options is a row of chips, not a popup: the chosen
            // one stays visible, which is what a two-value setting needs.
            if (field.options.length > 0 && field.options.length <= SEGMENT_LIMIT) {
                return (
                    <Segmented
                        label={label}
                        invalid={invalid}
                        options={field.options}
                        selected={[typeof value === "string" ? value : ""]}
                        onToggle={(next) => onChange(field.key, next[0] ?? "")}
                    />
                );
            }
            if (field.options.length === 0) {
                return (
                    <input
                        className="pm-input"
                        type="text"
                        id={id}
                        value={typeof value === "string" ? value : ""}
                        aria-invalid={invalid || undefined}
                        aria-describedby={describedBy}
                        placeholder={field.placeholder}
                        onChange={(event) => onChange(field.key, event.target.value)}
                    />
                );
            }
            return (
                <Dropdown
                    label={label}
                    compact
                    className="pm-dropdown"
                    value={typeof value === "string" ? value : ""}
                    options={field.options.map((option) => ({
                        value: option.value,
                        label: option.label || option.value,
                    }))}
                    onChange={(next) => onChange(field.key, next)}
                />
            );
        case "multiselect":
            if (field.options.length === 0) {
                return (
                    <TagsInput
                        id={id}
                        label={label}
                        items={listOf(value)}
                        placeholder={field.placeholder || t("plugins.field.addItem")}
                        onChange={(items) => onChange(field.key, items)}
                    />
                );
            }
            return (
                <Segmented
                    label={label}
                    invalid={invalid}
                    multi
                    options={field.options}
                    selected={listOf(value)}
                    onToggle={(next) => onChange(field.key, next)}
                />
            );
        case "list":
            return (
                <TagsInput
                    id={id}
                    label={label}
                    items={listOf(value)}
                    placeholder={field.placeholder || t("plugins.field.addItem")}
                    onChange={(items) => onChange(field.key, items)}
                />
            );
        case "keyvalue":
            return (
                <KeyValueEditor
                    value={value}
                    onChange={(next) => onChange(field.key, next)}
                />
            );
        case "boolean":
            // Rendered by the switch row above, which this branch never reaches.
            return null;
        case "number":
        case "integer": {
            const numeric =
                typeof value === "number" ? value : value == null ? null : Number(value);
            const step = field.step ?? (field.type === "integer" ? 1 : undefined);
            const slider =
                field.presentation === "slider" &&
                field.min != null &&
                field.max != null;
            const numberInput = (
                <input
                    className="pm-input"
                    type="number"
                    id={slider ? undefined : id}
                    value={numeric !== null && Number.isFinite(numeric) ? numeric : ""}
                    min={field.min ?? undefined}
                    max={field.max ?? undefined}
                    step={step ?? undefined}
                    placeholder={field.placeholder}
                    aria-invalid={invalid || undefined}
                    aria-describedby={describedBy}
                    onChange={(event) =>
                        onChange(
                            field.key,
                            event.target.value === "" ? null : Number(event.target.value)
                        )
                    }
                />
            );
            if (!slider) {
                return unitInsideField(field) ? (
                    <div className="pm-input-row">
                        {numberInput}
                        <span className="pm-suffix">{field.unit}</span>
                    </div>
                ) : (
                    numberInput
                );
            }
            return (
                <div className="pm-slider">
                    <input
                        type="range"
                        // The track is the labelled control when a slider is
                        // drawn; the number box beside it is the precise one.
                        id={id}
                        min={field.min ?? undefined}
                        max={field.max ?? undefined}
                        step={step ?? undefined}
                        value={
                            numeric !== null && Number.isFinite(numeric)
                                ? numeric
                                : field.min ?? 0
                        }
                        aria-label={label}
                        onChange={(event) =>
                            onChange(field.key, Number(event.target.value))
                        }
                    />
                    {numberInput}
                </div>
            );
        }
        case "json": {
            const text = typeof value === "string" ? value : "";
            const formatted = prettyJson(text);
            return (
                <div className="pm-stack">
                    <textarea
                        className="pm-input pm-textarea pm-textarea-mono"
                        id={id}
                        rows={6}
                        spellCheck={false}
                        value={text}
                        aria-invalid={invalid || undefined}
                        aria-describedby={describedBy}
                        placeholder={field.placeholder}
                        onChange={(event) => onChange(field.key, event.target.value)}
                    />
                    <div className="pm-field-tools pm-field-tools-start">
                        <button
                            type="button"
                            className="text-btn"
                            disabled={formatted === null || formatted === text}
                            onClick={() => onChange(field.key, formatted ?? text)}
                        >
                            <FontAwesomeIcon icon={faWandMagicSparkles} />
                            {t("plugins.field.formatJson")}
                        </button>
                    </div>
                </div>
            );
        }
        case "code":
            return (
                <textarea
                    className="pm-input pm-textarea pm-textarea-mono pm-code"
                    id={id}
                    rows={6}
                    spellCheck={false}
                    wrap="off"
                    value={typeof value === "string" ? value : ""}
                    aria-invalid={invalid || undefined}
                    aria-describedby={describedBy}
                    placeholder={field.placeholder}
                    onChange={(event) => onChange(field.key, event.target.value)}
                />
            );
        case "multiline":
            return (
                <textarea
                    className="pm-input pm-textarea"
                    id={id}
                    rows={4}
                    value={typeof value === "string" ? value : ""}
                    aria-invalid={invalid || undefined}
                    aria-describedby={describedBy}
                    placeholder={field.placeholder}
                    onChange={(event) => onChange(field.key, event.target.value)}
                />
            );
        case "secret":
            return (
                <SecretInput
                    id={id}
                    field={field}
                    label={label}
                    value={typeof value === "string" ? value : ""}
                    describedBy={describedBy}
                    onChange={(next) => onChange(field.key, next)}
                />
            );
        case "color":
            return (
                <div className="pm-input-row">
                    <input
                        className="pm-swatch"
                        type="color"
                        value={colorInputValue(value)}
                        aria-label={label}
                        onChange={(event) => onChange(field.key, event.target.value)}
                    />
                    <input
                        className="pm-input"
                        type="text"
                        id={id}
                        value={typeof value === "string" ? value : ""}
                        aria-invalid={invalid || undefined}
                        aria-describedby={describedBy}
                        placeholder={field.placeholder || "#1f6feb"}
                        onChange={(event) => onChange(field.key, event.target.value)}
                    />
                </div>
            );
        case "path": {
            const text = typeof value === "string" ? value : "";
            const directory = field.presentation === "directory";
            return (
                <div className="pm-input-row">
                    <input
                        className="pm-input"
                        type="text"
                        id={id}
                        value={text}
                        aria-invalid={invalid || undefined}
                        aria-describedby={describedBy}
                        placeholder={field.placeholder}
                        onChange={(event) => onChange(field.key, event.target.value)}
                    />
                    <button
                        type="button"
                        className="inline-edit-btn pm-pick"
                        title={t(
                            directory
                                ? "plugins.field.pickDirectory"
                                : "plugins.field.pickFile"
                        )}
                        aria-label={t(
                            directory
                                ? "plugins.field.pickDirectory"
                                : "plugins.field.pickFile"
                        )}
                        onClick={() => {
                            void openDialog({
                                multiple: false,
                                directory,
                                title: t(
                                    directory
                                        ? "plugins.field.pickDirectory"
                                        : "plugins.field.pickFile"
                                ),
                            })
                                .then((picked) => {
                                    if (typeof picked === "string") {
                                        onChange(field.key, picked);
                                    }
                                })
                                .catch(() => {});
                        }}
                    >
                        <FontAwesomeIcon icon={faFolderOpen} />
                    </button>
                    {isAbsolutePath(text) && (
                        <button
                            type="button"
                            className="pm-icon-btn"
                            title={t("plugins.field.reveal")}
                            aria-label={t("plugins.field.reveal")}
                            onClick={() => void revealItemInDir(text).catch(() => {})}
                        >
                            <FontAwesomeIcon icon={faArrowUpRightFromSquare} />
                        </button>
                    )}
                </div>
            );
        }
        case "url": {
            const text = typeof value === "string" ? value : "";
            const openable = /^https?:\/\//i.test(text.trim());
            return (
                <div className="pm-input-row">
                    <input
                        className="pm-input"
                        type="text"
                        id={id}
                        value={text}
                        inputMode="url"
                        aria-invalid={invalid || undefined}
                        aria-describedby={describedBy}
                        placeholder={field.placeholder || "https://"}
                        onChange={(event) => onChange(field.key, event.target.value)}
                    />
                    <button
                        type="button"
                        className="pm-icon-btn"
                        title={t("plugins.field.openUrl")}
                        aria-label={t("plugins.field.openUrl")}
                        disabled={!openable}
                        onClick={() => void openUrl(text.trim()).catch(() => {})}
                    >
                        <FontAwesomeIcon icon={faArrowUpRightFromSquare} />
                    </button>
                </div>
            );
        }
        default:
            return (
                <input
                    className="pm-input"
                    type="text"
                    id={id}
                    value={typeof value === "string" ? value : ""}
                    maxLength={field.max_length ?? undefined}
                    aria-invalid={invalid || undefined}
                    aria-describedby={describedBy}
                    placeholder={field.placeholder}
                    onChange={(event) => onChange(field.key, event.target.value)}
                />
            );
    }
}

/** One row of chips; `multi` turns the same shape into a toggle set. */
function Segmented({
    label,
    options,
    selected,
    multi,
    invalid,
    onToggle,
}: {
    label: string;
    options: { value: string; label: string }[];
    selected: string[];
    multi?: boolean;
    invalid?: boolean;
    onToggle: (next: string[]) => void;
}) {
    return (
        <div
            className={`pm-seg ${invalid ? "pm-seg-invalid" : ""}`}
            role={multi ? "group" : "radiogroup"}
            aria-label={label}
        >
            {options.map((option) => {
                const on = selected.includes(option.value);
                return (
                    <button
                        key={option.value}
                        type="button"
                        className={`pm-seg-item ${on ? "pm-seg-on" : ""}`}
                        role={multi ? "checkbox" : "radio"}
                        aria-checked={on}
                        onClick={() =>
                            onToggle(
                                multi
                                    ? on
                                        ? selected.filter((item) => item !== option.value)
                                        : [...selected, option.value]
                                    : [option.value]
                            )
                        }
                    >
                        {option.label || option.value}
                    </button>
                );
            })}
        </div>
    );
}

/** Enter or comma commits an item; Backspace on an empty box takes the last. */
function TagsInput({
    id,
    label,
    items,
    placeholder,
    onChange,
}: {
    id: string;
    label: string;
    items: string[];
    placeholder: string;
    onChange: (next: string[]) => void;
}) {
    const { t } = useI18n();
    const [text, setText] = useState("");
    const inputRef = useRef<HTMLInputElement | null>(null);

    function commit(raw: string) {
        const parts = listOf(raw);
        if (parts.length > 0) {
            const next = [...items];
            for (const part of parts) {
                if (!next.includes(part)) next.push(part);
            }
            if (next.length !== items.length) onChange(next);
        }
        setText("");
    }

    return (
        <div className="pm-tags" onClick={() => inputRef.current?.focus()}>
            {items.map((item, index) => (
                <span className="pm-tag" key={`${item}-${index}`}>
                    {item}
                    <button
                        type="button"
                        className="pm-tag-x"
                        aria-label={t("plugins.field.removeItem", { item })}
                        title={t("plugins.field.removeItem", { item })}
                        onClick={() => onChange(items.filter((_, at) => at !== index))}
                    >
                        <FontAwesomeIcon icon={faXmark} />
                    </button>
                </span>
            ))}
            <input
                ref={inputRef}
                id={id}
                className="pm-tag-input"
                type="text"
                value={text}
                aria-label={label}
                placeholder={items.length === 0 ? placeholder : ""}
                onChange={(event) => setText(event.target.value)}
                onKeyDown={(event) => {
                    if (event.key === "Enter" || event.key === ",") {
                        event.preventDefault();
                        commit(text);
                    } else if (
                        event.key === "Backspace" &&
                        text === "" &&
                        items.length > 0
                    ) {
                        onChange(items.slice(0, -1));
                    } else if (event.key === "Escape") {
                        setText("");
                    }
                }}
                onBlur={() => commit(text)}
            />
        </div>
    );
}

/**
 * The pair editor. Rows live here (not in the draft) because the draft holds
 * the stored *object*, whose keys come back sorted: rebuilding the rows from it
 * on every keystroke would move a row out from under the cursor. Local rows are
 * re-synced only when the value changes from somewhere else.
 */
function KeyValueEditor({
    value,
    onChange,
}: {
    value: unknown;
    onChange: (next: Record<string, string>) => void;
}) {
    const { t } = useI18n();
    const [rows, setRows] = useState<KeyValuePair[]>(() => pairsOf(value));
    /** Serialized form of what this editor last wrote (or loaded). */
    const echo = useRef(JSON.stringify(pairsOf(keyValueObject(pairsOf(value)))));

    useEffect(() => {
        const incoming = JSON.stringify(pairsOf(keyValueObject(pairsOf(value))));
        if (incoming === echo.current) return;
        echo.current = incoming;
        setRows(pairsOf(value));
    }, [value]);

    function commit(next: KeyValuePair[]) {
        setRows(next);
        const stored = keyValueObject(next);
        // Store what the parent will echo back, so the effect above leaves the
        // rows — and the row being typed in — alone.
        echo.current = JSON.stringify(pairsOf(stored));
        onChange(stored);
    }

    function replace(index: number, patch: Partial<KeyValuePair>) {
        commit(rows.map((row, at) => (at === index ? { ...row, ...patch } : row)));
    }

    return (
        <div className="pm-kv">
            {rows.map((row, index) => (
                <div className="pm-kv-row" key={index}>
                    <input
                        className="pm-input"
                        type="text"
                        value={row.key}
                        placeholder={t("plugins.field.rowKey")}
                        aria-label={t("plugins.field.rowKey")}
                        onChange={(event) => replace(index, { key: event.target.value })}
                    />
                    <input
                        className="pm-input"
                        type="text"
                        value={row.value}
                        placeholder={t("plugins.field.rowValue")}
                        aria-label={t("plugins.field.rowValue")}
                        onChange={(event) =>
                            replace(index, { value: event.target.value })
                        }
                    />
                    <button
                        type="button"
                        className="pm-icon-btn"
                        title={t("plugins.field.removeRow")}
                        aria-label={t("plugins.field.removeRow")}
                        onClick={() => commit(rows.filter((_, at) => at !== index))}
                    >
                        <FontAwesomeIcon icon={faXmark} />
                    </button>
                </div>
            ))}
            <button
                type="button"
                className="text-btn pm-kv-add"
                onClick={() => commit([...rows, { key: "", value: "" }])}
            >
                <FontAwesomeIcon icon={faPlus} />
                {t("plugins.field.addRow")}
            </button>
        </div>
    );
}

/**
 * A stored secret is never shown again, so the box starts empty and clearing it
 * is a deliberate act — said out loud below, because an empty password box
 * would otherwise read as "already gone".
 */
function SecretInput({
    id,
    field,
    label,
    value,
    describedBy,
    onChange,
}: {
    id: string;
    field: PluginConfigField;
    label: string;
    value: string;
    describedBy: string | undefined;
    onChange: (next: string | null) => void;
}) {
    const { t } = useI18n();
    const [revealed, setRevealed] = useState(false);
    /** Empty box on a field that has something stored: a pending removal. */
    const clearing = value === "" && field.has_value;

    return (
        <div className="pm-stack">
            <div className="pm-input-row">
                <input
                    className="pm-input"
                    type={revealed ? "text" : "password"}
                    id={id}
                    autoComplete="off"
                    value={value}
                    aria-label={label}
                    aria-describedby={describedBy}
                    maxLength={field.max_length ?? undefined}
                    placeholder={
                        field.has_value
                            ? t("plugins.secretStored")
                            : t("plugins.secretEmpty")
                    }
                    onChange={(event) => onChange(event.target.value)}
                />
                {value !== "" && (
                    <button
                        type="button"
                        className="pm-icon-btn"
                        title={t(
                            revealed
                                ? "plugins.field.hideSecret"
                                : "plugins.field.revealSecret"
                        )}
                        aria-label={t(
                            revealed
                                ? "plugins.field.hideSecret"
                                : "plugins.field.revealSecret"
                        )}
                        onClick={() => setRevealed((open) => !open)}
                    >
                        <FontAwesomeIcon icon={revealed ? faEyeSlash : faEye} />
                    </button>
                )}
                {field.has_value && value === "" && (
                    <button
                        type="button"
                        className="pm-icon-btn pm-icon-btn-danger"
                        title={t("plugins.field.clearSecret")}
                        aria-label={t("plugins.field.clearSecret")}
                        onClick={() => onChange("")}
                    >
                        <FontAwesomeIcon icon={faXmark} />
                    </button>
                )}
            </div>
            {clearing && (
                <p className="pm-hint pm-hint-danger">
                    {t("plugins.field.secretClearing")}
                    <button
                        type="button"
                        className="text-btn pm-inline-action"
                        onClick={() => onChange(null)}
                    >
                        {t("plugins.field.keepSecret")}
                    </button>
                </p>
            )}
        </div>
    );
}
