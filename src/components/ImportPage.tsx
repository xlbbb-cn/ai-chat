import { useCallback, useEffect, useMemo, useState } from "react";
import { importCatalogItems, listImportCatalog } from "../api";
import type { ImportCatalog, ImportItem, ImportReport, ImportSource } from "../types";
import { useI18n } from "../i18n";
import { FontAwesomeIcon, faAnglesLeft, faRotateRight } from "../icons";
import "./ImportPage.css";

interface Props {
  source: ImportSource;
  /** Back to the panel's own list. */
  onBack: () => void;
  /** Called once after an import wrote something, so the panel reloads. */
  onImported: () => void | Promise<void>;
}

/**
 * The second-level page both panels push for an import.
 *
 * It replaces the panel's list — same `.panel-header` bar, with a back arrow in
 * place of the collapse button, and "back" is the only way out other than the
 * panel closing. Everything it can reach lives in two curated repositories
 * (`repo_import.rs`), read through the index the Pages workflow packages
 * (`scripts/gen-import-index.py`); the page itself only names the source.
 */
export function ImportPage({ source, onBack, onImported }: Props) {
  const { t } = useI18n();

  const [catalog, setCatalog] = useState<ImportCatalog | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [importing, setImporting] = useState(false);
  const [report, setReport] = useState<ImportReport | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const next = await listImportCatalog(source);
      setCatalog(next);
      // A refreshed catalogue may have dropped an item that was checked.
      setSelected((prev) => {
        if (prev.size === 0) return prev;
        const ids = new Set(next.items.map((item) => item.id));
        const kept = new Set([...prev].filter((id) => ids.has(id)));
        return kept.size === prev.size ? prev : kept;
      });
    } catch (e) {
      setCatalog(null);
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [source]);

  useEffect(() => {
    load().catch(console.error);
  }, [load]);

  const visible = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const items = catalog?.items ?? [];
    if (!needle) return items;
    return items.filter(
      (item) =>
        item.name.toLowerCase().includes(needle) ||
        item.description.toLowerCase().includes(needle) ||
        item.group.toLowerCase().includes(needle),
    );
  }, [catalog, query]);

  const groups = useMemo(() => {
    const map = new Map<string, ImportItem[]>();
    for (const item of visible) {
      const bucket = map.get(item.group);
      if (bucket) bucket.push(item);
      else map.set(item.group, [item]);
    }
    return Array.from(map.entries()).map(([group, items]) => ({ group, items }));
  }, [visible]);

  const allVisibleSelected =
    visible.length > 0 && visible.every((item) => selected.has(item.id));

  function toggle(id: string) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function toggleAllVisible() {
    setSelected((prev) => {
      const next = new Set(prev);
      if (allVisibleSelected) {
        for (const item of visible) next.delete(item.id);
      } else {
        for (const item of visible) next.add(item.id);
      }
      return next;
    });
  }

  async function runImport() {
    if (!catalog || selected.size === 0 || importing) return;
    const ids = catalog.items.filter((item) => selected.has(item.id)).map((item) => item.id);
    setImporting(true);
    setError(null);
    setReport(null);
    try {
      const result = await importCatalogItems(source, ids);
      setReport(result);
      setSelected(new Set());
      if (result.imported.length > 0) {
        await onImported();
      }
      // Re-read the catalogue so the "installed" badges match the disk.
      const next = await listImportCatalog(source).catch(() => null);
      if (next) setCatalog(next);
    } catch (e) {
      setError(String(e));
    } finally {
      setImporting(false);
    }
  }

  const title =
    source === "skills" ? t("repoImport.titleSkills") : t("repoImport.titleAgents");
  const repoLabel =
    catalog?.repo ?? (source === "skills" ? "xlbbb-cn/skill" : "xlbbb-cn/agency-agents");

  return (
    <>
      <div className="panel-header">
        <div className="import-title-row">
          <button
            type="button"
            className="close-btn"
            onClick={onBack}
            title={t("repoImport.back")}
            aria-label={t("repoImport.back")}
          >
            <FontAwesomeIcon icon={faAnglesLeft} />
          </button>
          <h2>{title}</h2>
        </div>
        <button
          type="button"
          className="import-icon-btn"
          onClick={() => load().catch(console.error)}
          disabled={loading || importing}
          title={t("repoImport.refresh")}
          aria-label={t("repoImport.refresh")}
        >
          <FontAwesomeIcon icon={faRotateRight} spin={loading} />
        </button>
      </div>

      <div className="import-source-row">
        <span className="import-repo">github.com/{repoLabel}</span>
        {catalog && (
          <span className="import-repo-meta">
            {catalog.stale
              ? t("repoImport.stale", { time: catalog.fetched_at.slice(0, 10) })
              : t("repoImport.packaged", {
                  time: catalog.generated_at.slice(0, 10),
                  commit: catalog.commit.slice(0, 7) || "—",
                })}
          </span>
        )}
      </div>

      <div className="import-filter">
        <input
          className="panel-search-input"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={t("repoImport.searchPlaceholder")}
          aria-label={t("repoImport.searchPlaceholder")}
        />
        <div className="import-filter-row">
          <span className="import-count">
            {catalog
              ? t("repoImport.count", { count: visible.length, total: catalog.items.length })
              : " "}
          </span>
          {visible.length > 0 && !loading && (
            <button type="button" className="text-btn" onClick={toggleAllVisible}>
              {allVisibleSelected ? t("repoImport.clearSelection") : t("repoImport.selectAll")}
            </button>
          )}
        </div>
      </div>

      <div className="import-list">
        {loading && (
          <div className="import-empty">
            <FontAwesomeIcon icon={faRotateRight} spin />
            <span>{t("repoImport.loading")}</span>
            <span className="import-empty-hint">{t("repoImport.loadingHint")}</span>
          </div>
        )}

        {!loading && error && (
          <div className="import-empty">
            <span className="import-empty-error">{error}</span>
            <button type="button" className="text-btn" onClick={() => load().catch(console.error)}>
              {t("repoImport.retry")}
            </button>
          </div>
        )}

        {!loading && !error && visible.length === 0 && (
          <div className="import-empty">{t("repoImport.empty")}</div>
        )}

        {!loading &&
          groups.map((group) => (
            <div key={group.group || "__root"} className="import-group">
              <div className="import-group-title">
                <span>{group.group || t("repoImport.groupRoot")}</span>
                <span className="import-group-count">{group.items.length}</span>
              </div>
              {group.items.map((item) => (
                <label key={item.id} className="import-item" title={item.path}>
                  <input
                    type="checkbox"
                    checked={selected.has(item.id)}
                    onChange={() => toggle(item.id)}
                  />
                  <span className="import-item-info">
                    <span className="import-item-name">
                      {item.name}
                      {item.installed && (
                        <span className="import-badge">{t("repoImport.installed")}</span>
                      )}
                    </span>
                    {item.description && (
                      <span className="import-item-desc">{item.description}</span>
                    )}
                  </span>
                </label>
              ))}
            </div>
          ))}
      </div>

      <div className="import-footer">
        {report && (
          <div className="import-result">
            <span>{t("repoImport.resultImported", { count: report.imported.length })}</span>
            {report.imported.some((entry) => entry.skipped_files > 0) && (
              <span>
                {t("repoImport.resultSkippedFiles", {
                  count: report.imported.reduce((sum, entry) => sum + entry.skipped_files, 0),
                })}
              </span>
            )}
            {report.skipped.length > 0 && (
              <span>{t("repoImport.resultSkipped", { count: report.skipped.length })}</span>
            )}
            {report.failed.length > 0 && (
              <span className="import-result-error">
                {t("repoImport.resultFailed", { count: report.failed.length })}
              </span>
            )}
            {report.failed.slice(0, 3).map((failure) => (
              <span key={failure.id || failure.error} className="import-failure">
                {failure.id ? `${failure.id}: ` : ""}
                {failure.error}
              </span>
            ))}
          </div>
        )}
        <button
          type="button"
          className="btn-primary"
          onClick={() => runImport().catch(console.error)}
          disabled={selected.size === 0 || importing || loading}
        >
          {importing
            ? t("repoImport.importing")
            : t("repoImport.importSelected", { count: selected.size })}
        </button>
      </div>
    </>
  );
}
