import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowLeftRight,
  Check,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Download,
  ImagePlus,
  LayoutGrid,
  Loader2,
  Maximize2,
  Pencil,
  ScanSearch,
  SplitSquareHorizontal,
  Type,
  X,
  ZoomIn,
  ZoomOut,
} from 'lucide-react';
import {
  thumbDataUrl,
  type Api,
  type ChapterPage,
  type ChapterQaReport,
  type QaOverflowIssue,
  type QaPageSummary,
  type State,
} from '../api';
import type { PageRailStat } from './ChapterNavigator';
import { HfButton, HfSegmented } from './ui/HyperFlowControls';

type QAFilter = 'all' | 'approved' | 'check' | 'error';
type QAViewMode = 'final' | 'working' | 'original';
type QAInspectMode = 'compare' | 'final' | 'working' | 'original';
type QADensity = 'large' | 'medium' | 'compact';

// Module-level bounded LRU cache of pre-decoded HD QA preview blob URLs so re-entering QA
// or switching view modes never flashes black or re-fetches unchanged pages.
const QA_HD_CACHE_MAX = 48;
const qaHdUrlCache = new Map<string, string>();

function getCachedQaHdUrl(key: string): string | undefined {
  const hit = qaHdUrlCache.get(key);
  if (hit !== undefined) {
    qaHdUrlCache.delete(key);
    qaHdUrlCache.set(key, hit);
  }
  return hit;
}

function setCachedQaHdUrl(key: string, url: string): void {
  const existing = qaHdUrlCache.get(key);
  if (existing && existing !== url) {
    URL.revokeObjectURL(existing);
  }
  qaHdUrlCache.delete(key);
  qaHdUrlCache.set(key, url);
  while (qaHdUrlCache.size > QA_HD_CACHE_MAX) {
    const oldestKey = qaHdUrlCache.keys().next().value;
    if (!oldestKey) break;
    const oldestUrl = qaHdUrlCache.get(oldestKey);
    qaHdUrlCache.delete(oldestKey);
    if (oldestUrl) URL.revokeObjectURL(oldestUrl);
  }
}

async function predecodeBlobUrl(url: string): Promise<void> {
  if (typeof Image === 'undefined') return;
  await new Promise<void>(resolve => {
    const img = new Image();
    img.decoding = 'sync';
    img.onload = () => {
      if (typeof img.decode === 'function') {
        img.decode().then(() => resolve(), () => resolve());
      } else {
        resolve();
      }
    };
    img.onerror = () => resolve();
    img.src = url;
  });
}

function classifyPage(
  page: ChapterPage,
  stat?: PageRailStat,
  summary?: QaPageSummary,
): 'approved' | 'check' | 'error' {
  const overflowErr = summary ? summary.overflowCount : (stat?.errors ?? 0);
  const fontErr = summary?.missingFontCount ?? 0;
  const leftoverErr = summary?.leftoverTextCount ?? 0;
  if (overflowErr > 0 || fontErr > 0 || leftoverErr > 0) return 'error';
  if (summary?.approved || page.approved) return 'approved';
  const total = summary ? summary.totalBubbles : (stat ? stat.total : page.bubbles);
  const untranslated = summary?.untranslatedCount ?? Math.max(0, total - (stat ? stat.done : (page.translated ? total : 0)));
  if (total > 0 && untranslated === 0) {
    return 'approved';
  }
  return 'check';
}

export function QALightbox({
  api,
  pages,
  activePageId,
  pageStats,
  qaReport,
  disabled,
  onOpenPage,
  onJumpIssue,
  onQaReportChange,
  onExportChapter,
}: {
  api?: Api | null;
  pages: ChapterPage[];
  activePageId: string;
  pageStats?: Record<string, PageRailStat>;
  qaReport?: ChapterQaReport | null;
  disabled?: boolean;
  onOpenPage: (pageId: string) => void;
  onJumpIssue?: (issue: QaOverflowIssue) => void;
  onQaReportChange?: (next: ChapterQaReport, nextState?: State) => void;
  onExportChapter: () => void;
}) {
  const [filter, setFilter] = useState<QAFilter>('all');
  const [viewMode, setViewMode] = useState<QAViewMode>('final');
  const [density, setDensity] = useState<QADensity>('medium');
  const [hdUrls, setHdUrls] = useState<Record<string, string>>(() => {
    const seeded: Record<string, string> = {};
    for (const p of pages) {
      const k = `${p.id}:final:${p.revision}`;
      const hit = getCachedQaHdUrl(k);
      if (hit) seeded[k] = hit;
    }
    return seeded;
  });
  const hdUrlsRef = useRef<Record<string, string>>(hdUrls);

  // C7 Checklist interactive states
  const [scanningLeftover, setScanningLeftover] = useState(false);
  const [approvingBusy, setApprovingBusy] = useState(false);
  const [qaNotice, setQaNotice] = useState<string | null>(null);

  // Full-resolution 1:1 Lightbox Inspector & C8 Before/After Curtain Slider state
  const [inspectPageId, setInspectPageId] = useState<string | null>(null);
  const [inspectMode, setInspectMode] = useState<QAInspectMode>('compare');
  const [compareTarget, setCompareTarget] = useState<'final' | 'working'>('final');
  const [splitPct, setSplitPct] = useState<number>(50);
  const [inspectZoomFull, setInspectZoomFull] = useState(false);
  const [inspectUrl, setInspectUrl] = useState<string | null>(null);
  const [compareBeforeUrl, setCompareBeforeUrl] = useState<string | null>(null);
  const [compareAfterUrl, setCompareAfterUrl] = useState<string | null>(null);
  const [inspectLoading, setInspectLoading] = useState(false);
  const compareStageRef = useRef<HTMLDivElement | null>(null);
  const compareBeforeRef = useRef<HTMLImageElement | null>(null);
  const compareDividerRef = useRef<HTMLDivElement | null>(null);
  const draggingSplitRef = useRef(false);
  const splitPctRef = useRef(50);
  const dragRectRef = useRef<DOMRect | null>(null);
  const splitRafRef = useRef<number | null>(null);
  const pendingClientXRef = useRef<number | null>(null);

  const summaryByPageId = useMemo(() => {
    const map: Record<string, QaPageSummary> = {};
    for (const item of qaReport?.pages ?? []) {
      map[item.pageId] = item;
    }
    return map;
  }, [qaReport]);

  const counts = useMemo(() => {
    let approved = 0;
    let check = 0;
    let error = 0;
    for (const p of pages) {
      const status = classifyPage(p, pageStats?.[p.id], summaryByPageId[p.id]);
      if (status === 'approved') approved += 1;
      else if (status === 'error') error += 1;
      else check += 1;
    }
    return { all: pages.length, approved, check, error };
  }, [pages, pageStats, summaryByPageId]);

  const checklistTotals = useMemo(() => {
    const reportPages = qaReport?.pages ?? [];
    const overflow = qaReport?.totalOverflow ?? 0;
    const untranslated =
      qaReport?.totalUntranslated ??
      reportPages.reduce((acc, p) => acc + (p.untranslatedCount ?? 0), 0);
    const missingFontsCount =
      qaReport?.totalMissingFonts ??
      reportPages.reduce((acc, p) => acc + (p.missingFontCount ?? 0), 0);
    const missingFontNames = Array.from(
      new Set(reportPages.flatMap(p => p.missingFonts ?? [])),
    );
    const leftoverText =
      qaReport?.totalLeftoverText ??
      reportPages.reduce((acc, p) => acc + (p.leftoverTextCount ?? 0), 0);
    const scannedPages =
      qaReport?.leftoverScannedPages ??
      reportPages.filter(p => p.leftoverTextScanned).length;
    const approvedPages =
      qaReport?.approvedPages ??
      pages.filter(p => Boolean(summaryByPageId[p.id]?.approved || p.approved)).length;
    const allApproved = pages.length > 0 && approvedPages >= pages.length;
    const hasBlockers = overflow > 0 || untranslated > 0 || missingFontsCount > 0 || leftoverText > 0;
    return {
      overflow,
      untranslated,
      missingFontsCount,
      missingFontNames,
      leftoverText,
      scannedPages,
      approvedPages,
      allApproved,
      hasBlockers,
    };
  }, [qaReport, pages, summaryByPageId]);

  const visible = useMemo(() => {
    return pages
      .map((page, index) => ({
        page,
        index,
        summary: summaryByPageId[page.id],
        status: classifyPage(page, pageStats?.[page.id], summaryByPageId[page.id]),
        stat: pageStats?.[page.id],
      }))
      .filter(entry => filter === 'all' || entry.status === filter);
  }, [pages, pageStats, summaryByPageId, filter]);

  const pageSig = useMemo(
    () => pages.map(p => `${p.id}:${p.revision}`).join('|'),
    [pages],
  );

  // Load & pre-decode crisp Lanczos3-rendered previews (max 960px) in batches of 3.
  // Because each bitmap is pre-decoded BEFORE mounting on top of the permanent base thumbnail
  // and cached across QA visits, cards NEVER flash black when entering QA or switching layers.
  useEffect(() => {
    if (!api || pages.length === 0) return;
    const controller = new AbortController();
    let cancelled = false;

    // Immediately hydrate any already-cached HD URLs for this viewMode/revision
    const hydrated: Record<string, string> = {};
    let hasHydrated = false;
    for (const page of pages) {
      const key = `${page.id}:${viewMode}:${page.revision}`;
      if (!hdUrlsRef.current[key]) {
        const hit = getCachedQaHdUrl(key);
        if (hit) {
          hydrated[key] = hit;
          hasHydrated = true;
        }
      }
    }
    if (hasHydrated) {
      hdUrlsRef.current = { ...hdUrlsRef.current, ...hydrated };
      setHdUrls(prev => ({ ...prev, ...hydrated }));
    }

    const run = async () => {
      const queue = pages.filter(p => !getCachedQaHdUrl(`${p.id}:${viewMode}:${p.revision}`));
      if (queue.length === 0) return;
      const concurrency = 3;
      const worker = async () => {
        while (!cancelled && queue.length > 0) {
          const page = queue.shift();
          if (!page) break;
          const key = `${page.id}:${viewMode}:${page.revision}`;
          if (getCachedQaHdUrl(key)) continue;
          try {
            const url = await api.fetchPageImageUrl(page.id, viewMode, {
              fmt: 'jpeg',
              max: 960,
              revision: page.revision,
              signal: controller.signal,
            });
            if (cancelled) {
              URL.revokeObjectURL(url);
              return;
            }
            // Decode off-DOM first so Chromium paints the HD frame instantaneously with 0 black flash
            await predecodeBlobUrl(url);
            if (cancelled) {
              URL.revokeObjectURL(url);
              return;
            }
            setCachedQaHdUrl(key, url);
            hdUrlsRef.current = { ...hdUrlsRef.current, [key]: url };
            setHdUrls(prev => ({ ...prev, [key]: url }));
          } catch {
            // Fall back silently to crisp 600px page.thumbnail
          }
        }
      };
      await Promise.all(Array.from({ length: Math.min(concurrency, queue.length) }, () => worker()));
    };

    void run();

    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [api, viewMode, pageSig]);

  // C7 Actions: Scan leftover text on cleaned images & toggle "Siap Rilis"
  const handleScanLeftover = useCallback(
    async (pageId?: string, force = false) => {
      if (!api || scanningLeftover || pages.length === 0) return;
      setScanningLeftover(true);
      setQaNotice(null);
      try {
        const nextReport = await api.scanQaLeftover(pageId, force);
        onQaReportChange?.(nextReport);
        const found = nextReport.totalLeftoverText ?? 0;
        setQaNotice(
          found > 0
            ? `Ditemukan ${found} area sisa teks yang belum terhapus pada gambar Clean.`
            : 'Pemindaian selesai: tidak ada sisa teks mentah terdeteksi pada gambar Clean.',
        );
      } catch (err) {
        setQaNotice(err instanceof Error ? err.message : 'Gagal memindai sisa teks.');
      } finally {
        setScanningLeftover(false);
      }
    },
    [api, scanningLeftover, pages.length, onQaReportChange],
  );

  const handleToggleApprove = useCallback(
    async (opts: { pageId?: string; approveAll?: boolean; approved: boolean }) => {
      if (!api || approvingBusy || pages.length === 0) return;
      setApprovingBusy(true);
      setQaNotice(null);
      try {
        const res = await api.setQaApproved(opts);
        onQaReportChange?.(res.report, res.state);
        if (opts.approveAll && opts.approved) {
          setQaNotice(
            checklistTotals.hasBlockers
              ? 'Semua halaman ditandai Siap Rilis (masih ada catatan checklist untuk ditinjau).'
              : 'Seluruh chapter ditandai Siap Rilis — siap di-export!',
          );
        }
      } catch (err) {
        setQaNotice(err instanceof Error ? err.message : 'Gagal memperbarui status Siap Rilis.');
      } finally {
        setApprovingBusy(false);
      }
    },
    [api, approvingBusy, pages.length, onQaReportChange, checklistTotals.hasBlockers],
  );

  const inspectedIndex = useMemo(
    () => (inspectPageId ? pages.findIndex(p => p.id === inspectPageId) : -1),
    [pages, inspectPageId],
  );
  const inspectedPage = inspectedIndex >= 0 ? pages[inspectedIndex] : null;
  const inspectedSummary = inspectedPage ? summaryByPageId[inspectedPage.id] : undefined;

  const openInspector = useCallback(
    (pageId: string, mode: QAInspectMode) => {
      setInspectMode(mode);
      setInspectZoomFull(false);
      setSplitPct(50);
      setInspectPageId(pageId);
    },
    [],
  );

  // Load full native 1:1 PNG image(s) when Lightbox Inspector Modal is open
  useEffect(() => {
    if (!api || !inspectedPage) {
      setInspectUrl(null);
      setCompareBeforeUrl(null);
      setCompareAfterUrl(null);
      return;
    }
    const controller = new AbortController();
    let cancelled = false;
    const allocated: string[] = [];
    setInspectLoading(true);

    if (inspectMode === 'compare') {
      void Promise.all([
        api.fetchPageImageUrl(inspectedPage.id, 'original', {
          fmt: 'png',
          revision: inspectedPage.revision,
          signal: controller.signal,
        }),
        api.fetchPageImageUrl(inspectedPage.id, compareTarget, {
          fmt: 'png',
          revision: inspectedPage.revision,
          signal: controller.signal,
        }),
      ])
        .then(([beforeUrl, afterUrl]) => {
          if (cancelled) {
            URL.revokeObjectURL(beforeUrl);
            URL.revokeObjectURL(afterUrl);
            return;
          }
          allocated.push(beforeUrl, afterUrl);
          setCompareBeforeUrl(beforeUrl);
          setCompareAfterUrl(afterUrl);
        })
        .catch(() => {
          if (!cancelled) {
            setCompareBeforeUrl(null);
            setCompareAfterUrl(null);
          }
        })
        .finally(() => {
          if (!cancelled) setInspectLoading(false);
        });
    } else {
      void api
        .fetchPageImageUrl(inspectedPage.id, inspectMode, {
          fmt: 'png',
          revision: inspectedPage.revision,
          signal: controller.signal,
        })
        .then(url => {
          if (cancelled) {
            URL.revokeObjectURL(url);
            return;
          }
          allocated.push(url);
          setInspectUrl(url);
        })
        .catch(() => {
          if (!cancelled) setInspectUrl(null);
        })
        .finally(() => {
          if (!cancelled) setInspectLoading(false);
        });
    }

    return () => {
      cancelled = true;
      controller.abort();
      for (const u of allocated) URL.revokeObjectURL(u);
    };
  }, [api, inspectedPage?.id, inspectedPage?.revision, inspectMode, compareTarget]);

  // Keyboard navigation in Full-Resolution Inspector Modal
  useEffect(() => {
    if (!inspectedPage) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        setInspectPageId(null);
      } else if (event.key === 'ArrowLeft' && inspectedIndex > 0) {
        event.preventDefault();
        setInspectPageId(pages[inspectedIndex - 1].id);
      } else if (event.key === 'ArrowRight' && inspectedIndex < pages.length - 1) {
        event.preventDefault();
        setInspectPageId(pages[inspectedIndex + 1].id);
      } else if (event.key === 'z' || event.key === 'Z') {
        event.preventDefault();
        setInspectZoomFull(z => !z);
      } else if (inspectMode === 'compare' && event.key === '[') {
        event.preventDefault();
        setSplitPct(v => Math.max(0, v - 5));
      } else if (inspectMode === 'compare' && event.key === ']') {
        event.preventDefault();
        setSplitPct(v => Math.min(100, v + 5));
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [inspectedPage, inspectedIndex, pages, inspectMode]);

  const applySplitToDom = useCallback((pct: number) => {
    const clamped = Math.max(0, Math.min(100, pct));
    splitPctRef.current = clamped;
    if (compareBeforeRef.current) {
      compareBeforeRef.current.style.clipPath = `inset(0 ${(100 - clamped).toFixed(3)}% 0 0)`;
    }
    if (compareDividerRef.current) {
      compareDividerRef.current.style.left = `${clamped.toFixed(3)}%`;
    }
  }, []);

  useEffect(() => {
    applySplitToDom(splitPct);
  }, [splitPct, inspectMode, inspectPageId, compareBeforeUrl, applySplitToDom]);

  useEffect(() => {
    return () => {
      if (splitRafRef.current !== null) {
        cancelAnimationFrame(splitRafRef.current);
        splitRafRef.current = null;
      }
    };
  }, []);

  const updateSplitImmediate = useCallback(
    (clientX: number) => {
      const box = dragRectRef.current ?? compareStageRef.current?.getBoundingClientRect();
      if (!box || box.width <= 0) return;
      const pct = ((clientX - box.left) / box.width) * 100;
      applySplitToDom(pct);
    },
    [applySplitToDom],
  );

  const scheduleSplitUpdate = useCallback(
    (clientX: number) => {
      pendingClientXRef.current = clientX;
      if (splitRafRef.current !== null) return;
      splitRafRef.current = requestAnimationFrame(() => {
        splitRafRef.current = null;
        if (pendingClientXRef.current !== null) {
          updateSplitImmediate(pendingClientXRef.current);
        }
      });
    },
    [updateSplitImmediate],
  );

  const finishSplitDrag = useCallback(
    (el: HTMLDivElement, pointerId?: number) => {
      if (!draggingSplitRef.current) return;
      draggingSplitRef.current = false;
      el.classList.remove('is-dragging');
      if (splitRafRef.current !== null) {
        cancelAnimationFrame(splitRafRef.current);
        splitRafRef.current = null;
      }
      if (pendingClientXRef.current !== null) {
        updateSplitImmediate(pendingClientXRef.current);
        pendingClientXRef.current = null;
      }
      dragRectRef.current = null;
      if (pointerId !== undefined && el.hasPointerCapture(pointerId)) {
        el.releasePointerCapture(pointerId);
      }
      setSplitPct(splitPctRef.current);
    },
    [updateSplitImmediate],
  );

  const gridDensityClass =
    density === 'large' ? 'is-large' : density === 'compact' ? 'is-compact' : 'is-medium';

  const inspectedApproved = Boolean(inspectedSummary?.approved || inspectedPage?.approved);

  return (
    <section className="hf-qa-lightbox yw-tab-pane" aria-label="QA Lightbox">
      <div className="hf-qa-header">
        <div className="hf-qa-header-left">
          <h1 className="hf-qa-title">QA Lightbox</h1>
          <HfSegmented<QAFilter>
            value={filter}
            ariaLabel="Filter halaman QA"
            compact
            options={[
              { value: 'all', label: `Semua ${counts.all}` },
              { value: 'approved', label: `Siap ${counts.approved}` },
              { value: 'check', label: `Cek ${counts.check}` },
              {
                value: 'error',
                label: (
                  <>
                    <AlertTriangle size={11} strokeWidth={1.75} style={{ color: 'var(--status-error)' }} aria-hidden="true" />
                    <span>{counts.error}</span>
                  </>
                ),
              },
            ]}
            onChange={setFilter}
          />
        </div>

        <div className="hf-qa-header-right">
          <button
            type="button"
            className="hf-qa-compare-cta"
            disabled={disabled || pages.length === 0}
            title="Buka Slider Perbandingan Sebelum / Sesudah (Raw vs Final/Clean) resolusi penuh"
            onClick={() => {
              const targetId = pages.some(p => p.id === activePageId) ? activePageId : pages[0]?.id;
              if (targetId) openInspector(targetId, 'compare');
            }}
          >
            <SplitSquareHorizontal size={14} strokeWidth={1.9} aria-hidden="true" />
            <span>Bandingkan Raw ↔ Final</span>
          </button>

          <HfSegmented<QAViewMode>
            value={viewMode}
            ariaLabel="Lapisan pratinjau QA"
            compact
            options={[
              { value: 'final', label: 'Final', title: 'Hasil akhir (bersih + teks terjemahan)' },
              { value: 'working', label: 'Clean', title: 'Halaman bersih tanpa teks' },
              { value: 'original', label: 'Raw', title: 'Halaman asli sebelum dibersihkan' },
            ]}
            onChange={setViewMode}
          />

          <HfSegmented<QADensity>
            value={density}
            ariaLabel="Ukuran kartu QA"
            compact
            options={[
              { value: 'large', label: 'Besar', title: '3 kolom (detail maksimal)' },
              { value: 'medium', label: 'Sedang', title: '4 kolom (seimbang)' },
              { value: 'compact', label: <LayoutGrid size={12} strokeWidth={1.75} aria-hidden="true" />, title: '5 kolom (ringkas)' },
            ]}
            onChange={setDensity}
          />

          {/* Strictly 1 Primary CTA on QA screen */}
          <HfButton
            variant="primary"
            shortcut="Ctrl+E"
            disabled={disabled || pages.length === 0}
            onClick={onExportChapter}
          >
            <Download size={15} strokeWidth={1.75} aria-hidden="true" />
            <span>Export Chapter</span>
          </HfButton>
        </div>
      </div>

      {/* C7: Chapter QA Checklist Bar + 1-Click "Siap Rilis" */}
      <div className="hf-qa-checklist-bar" role="region" aria-label="Checklist QA Chapter">
        <div className="hf-qa-checklist-items">
          <span
            className={`hf-qa-check-pill ${checklistTotals.overflow === 0 ? 'is-ok' : 'is-err'}`}
            title="Cek teks keluar batas aman balon/kotak lintas seluruh halaman"
          >
            {checklistTotals.overflow === 0 ? <Check size={12} strokeWidth={2.2} /> : <AlertTriangle size={12} strokeWidth={2} />}
            <span>Overflow: {checklistTotals.overflow === 0 ? 'Aman' : `${checklistTotals.overflow} balon`}</span>
          </span>

          <span
            className={`hf-qa-check-pill ${checklistTotals.untranslated === 0 ? 'is-ok' : 'is-warn'}`}
            title="Balon aktif yang belum memiliki teks terjemahan"
          >
            {checklistTotals.untranslated === 0 ? <Check size={12} strokeWidth={2.2} /> : <AlertTriangle size={12} strokeWidth={2} />}
            <span>
              Terjemahan: {checklistTotals.untranslated === 0 ? 'Lengkap' : `${checklistTotals.untranslated} belum diisi`}
            </span>
          </span>

          <span
            className={`hf-qa-check-pill ${checklistTotals.missingFontsCount === 0 ? 'is-ok' : 'is-err'}`}
            title={
              checklistTotals.missingFontNames.length > 0
                ? `Font hilang / fallback: ${checklistTotals.missingFontNames.join(', ')}`
                : 'Semua font yang dipakai tersedia di perangkat ini'
            }
          >
            {checklistTotals.missingFontsCount === 0 ? <Check size={12} strokeWidth={2.2} /> : <Type size={12} strokeWidth={2} />}
            <span>
              Font: {checklistTotals.missingFontsCount === 0 ? 'Tersedia' : `${checklistTotals.missingFontsCount} fallback`}
            </span>
          </span>

          <button
            type="button"
            disabled={disabled || !api || scanningLeftover || pages.length === 0}
            onClick={() => void handleScanLeftover(undefined, checklistTotals.scannedPages >= pages.length)}
            className={`hf-qa-check-btn ${
              checklistTotals.scannedPages === 0
                ? ''
                : checklistTotals.leftoverText === 0
                  ? 'is-ok'
                  : 'is-err'
            }`}
            title="Jalankan deteksi Ogkalu pada gambar Clean untuk memastikan tidak ada sisa teks Jepang/raw yang tertinggal"
          >
            {scanningLeftover ? (
              <Loader2 size={12} className="hf-set-spin" aria-hidden="true" />
            ) : (
              <ScanSearch size={12} strokeWidth={2} aria-hidden="true" />
            )}
            <span>
              {scanningLeftover
                ? 'Memindai sisa teks…'
                : checklistTotals.scannedPages === 0
                  ? 'Scan Sisa Teks (Clean)'
                  : checklistTotals.leftoverText === 0
                    ? `Sisa Teks: Bersih (${checklistTotals.scannedPages}/${pages.length})`
                    : `Sisa Teks: ${checklistTotals.leftoverText} area · Scan ulang`}
            </span>
          </button>
        </div>

        <button
          type="button"
          disabled={disabled || !api || approvingBusy || pages.length === 0}
          onClick={() =>
            void handleToggleApprove({
              approveAll: true,
              approved: !checklistTotals.allApproved,
            })
          }
          className={`hf-qa-release-btn ${checklistTotals.allApproved ? 'is-ready' : ''}`}
          title={
            checklistTotals.allApproved
              ? 'Klik untuk batalkan tanda Siap Rilis seluruh halaman'
              : 'Tandai seluruh halaman di chapter ini sebagai Siap Rilis'
          }
        >
          <CheckCircle2 size={14} strokeWidth={2} aria-hidden="true" />
          <span>
            {checklistTotals.allApproved
              ? `Siap Rilis (${checklistTotals.approvedPages}/${pages.length})`
              : `Tandai Siap Rilis (${checklistTotals.approvedPages}/${pages.length})`}
          </span>
        </button>
      </div>

      {qaNotice && (
        <div className="hf-qa-notice-row" role="status">
          <span>{qaNotice}</span>
          <button
            type="button"
            className="hf-qa-notice-close"
            aria-label="Tutup pemberitahuan"
            onClick={() => setQaNotice(null)}
          >
            <X size={12} />
          </button>
        </div>
      )}

      {qaReport && qaReport.issues.length > 0 && (
        <div
          role="region"
          aria-label="Overflow lintas halaman"
          className="hf-qa-overflow-banner"
        >
          <div className="hf-qa-overflow-title">
            <AlertTriangle size={14} strokeWidth={2} aria-hidden="true" />
            <span>{qaReport.totalOverflow} bubble overflow terdeteksi lintas halaman</span>
          </div>
          <div className="hf-qa-overflow-chips">
            {qaReport.issues.map(issue => (
              <button
                key={`${issue.pageId}:${issue.dialogueId}`}
                type="button"
                disabled={disabled}
                title={`${issue.reason} (${issue.effectiveSize} px)`}
                onClick={() => (onJumpIssue ? onJumpIssue(issue) : onOpenPage(issue.pageId))}
                className="hf-qa-overflow-chip"
              >
                <span className="hf-qa-overflow-chip-loc">
                  Hal. {String(issue.pageIndex + 1).padStart(2, '0')} · {issue.label}
                </span>
                <span className="hf-qa-overflow-chip-text">{issue.text}</span>
              </button>
            ))}
          </div>
        </div>
      )}

      <div className="hf-qa-scroll">
        <div className={`hf-qa-grid ${gridDensityClass}`}>
          {visible.map(({ page, index, summary, status, stat }) => {
            const isCurrent = page.id === activePageId;
            const total = summary ? summary.totalBubbles : (stat ? stat.total : page.bubbles);
            const done = summary ? summary.translatedCount : (stat ? stat.done : (page.translated ? total : 0));
            const hdKey = `${page.id}:${viewMode}:${page.revision}`;
            const thumbSrc = thumbDataUrl(page.thumbnail);
            const hdSrc = hdUrls[hdKey] ?? getCachedQaHdUrl(hdKey);
            const pageNum = String(index + 1).padStart(2, '0');
            const isApproved = Boolean(summary?.approved || page.approved);
            const ovCount = summary?.overflowCount ?? (stat?.errors ?? 0);
            const untransCount = summary?.untranslatedCount ?? 0;
            const fontMiss = summary?.missingFontCount ?? 0;
            const leftoverCount = summary?.leftoverTextCount ?? 0;

            return (
              <article
                key={page.id}
                className={`hf-qa-card ${status === 'error' ? 'is-error' : ''} ${isCurrent ? 'is-active' : ''}`}
              >
                <div
                  role="button"
                  tabIndex={0}
                  className="hf-qa-card-surface"
                  onClick={() => openInspector(page.id, 'compare')}
                  onKeyDown={event => {
                    if (event.key === 'Enter' || event.key === ' ') {
                      event.preventDefault();
                      openInspector(page.id, 'compare');
                    }
                  }}
                  aria-label={`Bandingkan Halaman ${pageNum} (Raw vs Final)`}
                >
                  <div className="hf-qa-thumb">
                    {thumbSrc || hdSrc ? (
                      <>
                        {thumbSrc && (
                          <img
                            className="hf-qa-thumb-base"
                            src={thumbSrc}
                            alt={hdSrc ? '' : `Halaman ${pageNum}`}
                            aria-hidden={Boolean(hdSrc)}
                          />
                        )}
                        {hdSrc && (
                          <img
                            className="hf-qa-thumb-hd"
                            src={hdSrc}
                            alt={`Halaman ${pageNum}`}
                          />
                        )}
                      </>
                    ) : (
                      <div className="hf-qa-thumb-empty">
                        <ImagePlus size={22} strokeWidth={1.5} aria-hidden="true" />
                      </div>
                    )}

                    <span className={`hf-qa-page-pill ${isCurrent ? 'is-active' : ''}`}>
                      {pageNum}
                    </span>

                    <div className="hf-qa-hover-meta">
                      <span>{page.width} × {page.height}</span>
                      <span>Klik untuk Bandingkan</span>
                    </div>
                  </div>

                  {/* Per-page mini checklist badges when issues exist */}
                  {(ovCount > 0 || fontMiss > 0 || leftoverCount > 0 || untransCount > 0) && (
                    <div className="hf-qa-card-issues">
                      {ovCount > 0 && <span className="hf-qa-mini-tag is-err">Overflow {ovCount}</span>}
                      {leftoverCount > 0 && <span className="hf-qa-mini-tag is-err">Sisa teks {leftoverCount}</span>}
                      {fontMiss > 0 && <span className="hf-qa-mini-tag is-err">Font {fontMiss}</span>}
                      {untransCount > 0 && <span className="hf-qa-mini-tag is-warn">Belum TL {untransCount}</span>}
                    </div>
                  )}

                  <div className="hf-qa-card-foot">
                    <div className="hf-qa-card-meta">
                      <span className="hf-qa-card-label">Halaman {pageNum}</span>
                      <span className="hf-qa-card-sub" title={page.name}>
                        {total > 0 ? `${done}/${total} balon` : page.cleaned ? 'Sudah bersih' : 'Belum diproses'}
                      </span>
                    </div>

                    <button
                      type="button"
                      disabled={disabled || !api || approvingBusy}
                      onClick={event => {
                        event.stopPropagation();
                        void handleToggleApprove({ pageId: page.id, approved: !isApproved });
                      }}
                      title={isApproved ? 'Batalkan Siap Rilis halaman ini' : 'Tandai halaman ini Siap Rilis'}
                      className={`hf-qa-status-pill is-clickable ${
                        isApproved
                          ? 'is-approved'
                          : status === 'error'
                            ? 'is-error'
                            : 'is-check'
                      }`}
                    >
                      {isApproved ? (
                        <>
                          <Check size={11} strokeWidth={2.25} aria-hidden="true" />
                          <span>Siap</span>
                        </>
                      ) : status === 'error' ? (
                        <>
                          <AlertTriangle size={11} strokeWidth={2} aria-hidden="true" />
                          <span>{ovCount + fontMiss + leftoverCount}</span>
                        </>
                      ) : (
                        <span>Cek</span>
                      )}
                    </button>
                  </div>

                  <div className="hf-qa-card-actions">
                    <button
                      type="button"
                      className="hf-qa-card-btn is-compare"
                      title="Bandingkan Sebelum/Sesudah (Slider Tirai)"
                      onClick={event => {
                        event.stopPropagation();
                        openInspector(page.id, 'compare');
                      }}
                    >
                      <SplitSquareHorizontal size={12} strokeWidth={1.9} aria-hidden="true" />
                      <span>Bandingkan</span>
                    </button>
                    <button
                      type="button"
                      className="hf-qa-card-btn"
                      title="Lihat 1:1 resolusi penuh"
                      onClick={event => {
                        event.stopPropagation();
                        openInspector(page.id, viewMode);
                      }}
                    >
                      <Maximize2 size={12} strokeWidth={1.8} aria-hidden="true" />
                      <span>1:1</span>
                    </button>
                    <button
                      type="button"
                      className="hf-qa-card-btn"
                      title="Buka halaman ini di tab Typeset"
                      onClick={event => {
                        event.stopPropagation();
                        onOpenPage(page.id);
                      }}
                    >
                      <Pencil size={12} strokeWidth={1.8} aria-hidden="true" />
                      <span>Edit</span>
                    </button>
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      </div>

      {/* Full-Resolution 1:1 QA Inspector & C8 Before/After Curtain Slider Modal */}
      {inspectedPage && (
        <div
          className="hf-qa-inspect-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={`Inspeksi resolusi penuh Halaman ${String(inspectedIndex + 1).padStart(2, '0')}`}
          onPointerDown={event => {
            if (event.target === event.currentTarget) setInspectPageId(null);
          }}
        >
          <div className="hf-qa-inspect-shell">
            <header className="hf-qa-inspect-bar">
              <div className="hf-qa-inspect-info">
                <span className="hf-qa-inspect-title">
                  Halaman {String(inspectedIndex + 1).padStart(2, '0')} / {pages.length}
                </span>
                <span className="hf-qa-inspect-meta">
                  {inspectedPage.name} · {inspectedPage.width} × {inspectedPage.height}
                </span>
              </div>

              <div className="hf-qa-inspect-actions">
                <HfSegmented<QAInspectMode>
                  value={inspectMode}
                  ariaLabel="Mode inspeksi halaman"
                  compact
                  options={[
                    { value: 'compare', label: 'Bandingkan', title: 'Slider Sebelum / Sesudah (Raw vs Final/Clean)' },
                    { value: 'final', label: 'Final' },
                    { value: 'working', label: 'Clean' },
                    { value: 'original', label: 'Raw' },
                  ]}
                  onChange={setInspectMode}
                />

                {inspectMode === 'compare' && (
                  <HfSegmented<'final' | 'working'>
                    value={compareTarget}
                    ariaLabel="Target perbandingan kanan"
                    compact
                    options={[
                      { value: 'final', label: 'Raw ↔ Final' },
                      { value: 'working', label: 'Raw ↔ Clean' },
                    ]}
                    onChange={setCompareTarget}
                  />
                )}

                <button
                  type="button"
                  className={`hf-qa-inspect-btn ${inspectZoomFull ? 'is-active' : ''}`}
                  title="Ganti skala tampilan (Z)"
                  onClick={() => setInspectZoomFull(z => !z)}
                >
                  {inspectZoomFull ? <ZoomOut size={14} /> : <ZoomIn size={14} />}
                  <span>{inspectZoomFull ? 'Pas Layar' : '100% Asli'}</span>
                </button>

                <button
                  type="button"
                  disabled={disabled || !api || approvingBusy}
                  className={`hf-qa-inspect-btn ${inspectedApproved ? 'is-approved' : ''}`}
                  onClick={() =>
                    void handleToggleApprove({
                      pageId: inspectedPage.id,
                      approved: !inspectedApproved,
                    })
                  }
                >
                  <CheckCircle2 size={14} />
                  <span>{inspectedApproved ? 'Siap Rilis ✓' : 'Siap Rilis'}</span>
                </button>

                <button
                  type="button"
                  className="hf-qa-inspect-btn is-primary"
                  onClick={() => {
                    const targetId = inspectedPage.id;
                    setInspectPageId(null);
                    onOpenPage(targetId);
                  }}
                >
                  <Pencil size={13} />
                  <span>Edit di Typeset</span>
                </button>

                <button
                  type="button"
                  className="hf-qa-inspect-close"
                  aria-label="Tutup inspeksi (Esc)"
                  onClick={() => setInspectPageId(null)}
                >
                  <X size={16} />
                </button>
              </div>
            </header>

            {/* Per-Page QA Checklist Strip inside Inspector */}
            <div className="hf-qa-inspect-checklist">
              <span className={`hf-qa-check-pill ${(inspectedSummary?.overflowCount ?? 0) === 0 ? 'is-ok' : 'is-err'}`}>
                {(inspectedSummary?.overflowCount ?? 0) === 0 ? <Check size={11} /> : <AlertTriangle size={11} />}
                <span>Overflow: {inspectedSummary?.overflowCount ?? 0}</span>
              </span>
              <span className={`hf-qa-check-pill ${(inspectedSummary?.untranslatedCount ?? 0) === 0 ? 'is-ok' : 'is-warn'}`}>
                {(inspectedSummary?.untranslatedCount ?? 0) === 0 ? <Check size={11} /> : <AlertTriangle size={11} />}
                <span>Belum TL: {inspectedSummary?.untranslatedCount ?? 0}</span>
              </span>
              <span className={`hf-qa-check-pill ${(inspectedSummary?.missingFontCount ?? 0) === 0 ? 'is-ok' : 'is-err'}`}>
                {(inspectedSummary?.missingFontCount ?? 0) === 0 ? <Check size={11} /> : <Type size={11} />}
                <span>
                  Font: {(inspectedSummary?.missingFontCount ?? 0) === 0
                    ? 'Aman'
                    : inspectedSummary?.missingFonts?.join(', ') || `${inspectedSummary?.missingFontCount} hilang`}
                </span>
              </span>
              <button
                type="button"
                disabled={disabled || !api || scanningLeftover}
                onClick={() => void handleScanLeftover(inspectedPage.id, true)}
                className={`hf-qa-check-btn ${
                  !inspectedSummary?.leftoverTextScanned
                    ? ''
                    : (inspectedSummary?.leftoverTextCount ?? 0) === 0
                      ? 'is-ok'
                      : 'is-err'
                }`}
              >
                {scanningLeftover ? <Loader2 size={11} className="hf-set-spin" /> : <ScanSearch size={11} />}
                <span>
                  {!inspectedSummary?.leftoverTextScanned
                    ? 'Scan sisa teks hal. ini'
                    : (inspectedSummary?.leftoverTextCount ?? 0) === 0
                      ? 'Sisa teks: Bersih'
                      : `Sisa teks: ${inspectedSummary?.leftoverTextCount} area`}
                </span>
              </button>
              {inspectMode === 'compare' && (
                <span className="hf-qa-inspect-hint">
                  Geser garis tengah (atau tombol [ / ]) untuk membandingkan Raw vs {compareTarget === 'final' ? 'Final' : 'Clean'}
                </span>
              )}
            </div>

            <div className={`hf-qa-inspect-stage ${inspectZoomFull ? 'is-zoom-full' : ''}`}>
              {inspectedIndex > 0 && (
                <button
                  type="button"
                  className="hf-qa-inspect-nav is-prev"
                  aria-label="Halaman sebelumnya (Panah Kiri)"
                  onClick={() => setInspectPageId(pages[inspectedIndex - 1].id)}
                >
                  <ChevronLeft size={22} />
                </button>
              )}

              <div className="hf-qa-inspect-scroll">
                {inspectMode === 'compare' ? (
                  <div
                    ref={compareStageRef}
                    className={`hf-qa-compare-box ${inspectZoomFull ? 'is-full' : 'is-fit'}`}
                    onPointerDown={event => {
                      draggingSplitRef.current = true;
                      dragRectRef.current = event.currentTarget.getBoundingClientRect();
                      event.currentTarget.classList.add('is-dragging');
                      event.currentTarget.setPointerCapture(event.pointerId);
                      updateSplitImmediate(event.clientX);
                    }}
                    onPointerMove={event => {
                      if (!draggingSplitRef.current) return;
                      scheduleSplitUpdate(event.clientX);
                    }}
                    onPointerUp={event => {
                      finishSplitDrag(event.currentTarget, event.pointerId);
                    }}
                    onPointerCancel={event => {
                      finishSplitDrag(event.currentTarget, event.pointerId);
                    }}
                  >
                    <img
                      src={
                        compareAfterUrl ??
                        hdUrls[`${inspectedPage.id}:${compareTarget}:${inspectedPage.revision}`] ??
                        thumbDataUrl(inspectedPage.thumbnail) ??
                        ''
                      }
                      alt={`Sesudah (${compareTarget})`}
                      draggable={false}
                      className={`hf-qa-compare-base ${inspectZoomFull ? 'is-full' : 'is-fit'} ${inspectLoading && !compareAfterUrl ? 'is-loading' : ''}`}
                    />
                    {compareBeforeUrl && (
                      <img
                        ref={compareBeforeRef}
                        src={compareBeforeUrl}
                        alt="Sebelum (Raw)"
                        draggable={false}
                        className="hf-qa-compare-before"
                        style={{ clipPath: `inset(0 ${100 - splitPct}% 0 0)` }}
                      />
                    )}
                    <span className="hf-qa-compare-badge is-left">SEBELUM · Raw</span>
                    <span className="hf-qa-compare-badge is-right">
                      SESUDAH · {compareTarget === 'final' ? 'Final' : 'Clean'}
                    </span>
                    <div
                      ref={compareDividerRef}
                      className="hf-qa-compare-divider"
                      style={{ left: `${splitPct}%` }}
                      aria-hidden="true"
                    >
                      <span className="hf-qa-compare-knob">
                        <ArrowLeftRight size={14} strokeWidth={2} />
                      </span>
                    </div>
                  </div>
                ) : (
                  <div className="hf-qa-single-wrap">
                    <img
                      src={
                        inspectUrl ??
                        hdUrls[`${inspectedPage.id}:${inspectMode}:${inspectedPage.revision}`] ??
                        thumbDataUrl(inspectedPage.thumbnail) ??
                        ''
                      }
                      alt={`Halaman ${inspectedIndex + 1} (${inspectMode})`}
                      className={`hf-qa-inspect-img ${inspectZoomFull ? 'is-full' : 'is-fit'} ${inspectLoading && !inspectUrl ? 'is-loading' : ''}`}
                      onClick={() => setInspectZoomFull(z => !z)}
                    />
                    {/* Highlight leftover uncleaned raw text boxes when detected on Clean/Final */}
                    {inspectMode !== 'original' &&
                      (inspectedSummary?.leftoverTextRects?.length ?? 0) > 0 &&
                      inspectedPage.width > 0 &&
                      inspectedPage.height > 0 && (
                        <div className="hf-qa-leftover-overlay" aria-hidden="true">
                          {inspectedSummary!.leftoverTextRects!.map((r, i) => (
                            <span
                              key={i}
                              className="hf-qa-leftover-box"
                              style={{
                                left: `${(r[0] / inspectedPage.width) * 100}%`,
                                top: `${(r[1] / inspectedPage.height) * 100}%`,
                                width: `${(r[2] / inspectedPage.width) * 100}%`,
                                height: `${(r[3] / inspectedPage.height) * 100}%`,
                              }}
                            />
                          ))}
                        </div>
                      )}
                  </div>
                )}
              </div>

              {inspectedIndex < pages.length - 1 && (
                <button
                  type="button"
                  className="hf-qa-inspect-nav is-next"
                  aria-label="Halaman berikutnya (Panah Kanan)"
                  onClick={() => setInspectPageId(pages[inspectedIndex + 1].id)}
                >
                  <ChevronRight size={22} />
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
