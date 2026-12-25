import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
  ChevronLeft,
  ChevronRight,
  Download,
  ImagePlus,
  LayoutGrid,
  Maximize2,
  Pencil,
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
} from '../api';
import type { PageRailStat } from './ChapterNavigator';
import { HfButton, HfSegmented } from './ui/HyperFlowControls';

type QAFilter = 'all' | 'approved' | 'check' | 'error';
type QAViewMode = 'final' | 'working' | 'original';
type QADensity = 'large' | 'medium' | 'compact';

function classifyPage(page: ChapterPage, stat?: PageRailStat): 'approved' | 'check' | 'error' {
  const errors = stat?.errors ?? 0;
  if (errors > 0) return 'error';
  const total = stat ? stat.total : page.bubbles;
  const done = stat ? stat.done : (page.translated ? total : 0);
  if ((total > 0 && done >= total) || (Boolean(page.translated) && total === 0)) {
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
  onExportChapter: () => void;
}) {
  const [filter, setFilter] = useState<QAFilter>('all');
  const [viewMode, setViewMode] = useState<QAViewMode>('final');
  const [density, setDensity] = useState<QADensity>('medium');
  const [hdUrls, setHdUrls] = useState<Record<string, string>>({});
  const hdUrlsRef = useRef<Record<string, string>>({});

  // Full-resolution 1:1 Lightbox Inspector Modal state
  const [inspectPageId, setInspectPageId] = useState<string | null>(null);
  const [inspectMode, setInspectMode] = useState<QAViewMode>('final');
  const [inspectZoomFull, setInspectZoomFull] = useState(false);
  const [inspectUrl, setInspectUrl] = useState<string | null>(null);
  const [inspectLoading, setInspectLoading] = useState(false);

  const counts = useMemo(() => {
    let approved = 0;
    let check = 0;
    let error = 0;
    for (const p of pages) {
      const status = classifyPage(p, pageStats?.[p.id]);
      if (status === 'approved') approved += 1;
      else if (status === 'error') error += 1;
      else check += 1;
    }
    return { all: pages.length, approved, check, error };
  }, [pages, pageStats]);

  const visible = useMemo(() => {
    return pages
      .map((page, index) => ({
        page,
        index,
        status: classifyPage(page, pageStats?.[page.id]),
        stat: pageStats?.[page.id],
      }))
      .filter(entry => filter === 'all' || entry.status === filter);
  }, [pages, pageStats, filter]);

  const pageSig = useMemo(
    () => pages.map(p => `${p.id}:${p.revision}`).join('|'),
    [pages],
  );

  // Load crisp Lanczos3-rendered previews (max 960px) for every page in batches of 3
  useEffect(() => {
    if (!api || pages.length === 0) return;
    const controller = new AbortController();
    let cancelled = false;
    const created: string[] = [];

    const run = async () => {
      const queue = [...pages];
      const concurrency = 3;
      const worker = async () => {
        while (!cancelled && queue.length > 0) {
          const page = queue.shift();
          if (!page) break;
          const key = `${page.id}:${viewMode}:${page.revision}`;
          if (hdUrlsRef.current[key]) continue;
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
            created.push(url);
            hdUrlsRef.current = { ...hdUrlsRef.current, [key]: url };
            setHdUrls(prev => ({ ...prev, [key]: url }));
          } catch {
            // Fall back silently to crisp 600px page.thumbnail
          }
        }
      };
      await Promise.all(Array.from({ length: Math.min(concurrency, pages.length) }, () => worker()));
    };

    void run();

    return () => {
      cancelled = true;
      controller.abort();
      for (const u of created) URL.revokeObjectURL(u);
      const next = { ...hdUrlsRef.current };
      for (const k of Object.keys(next)) {
        if (created.includes(next[k])) delete next[k];
      }
      hdUrlsRef.current = next;
    };
  }, [api, viewMode, pageSig]);

  const inspectedIndex = useMemo(
    () => (inspectPageId ? pages.findIndex(p => p.id === inspectPageId) : -1),
    [pages, inspectPageId],
  );
  const inspectedPage = inspectedIndex >= 0 ? pages[inspectedIndex] : null;

  const openInspector = useCallback(
    (pageId: string) => {
      setInspectMode(viewMode);
      setInspectZoomFull(false);
      setInspectPageId(pageId);
    },
    [viewMode],
  );

  // Load full native 1:1 PNG image when Lightbox Inspector Modal is open
  useEffect(() => {
    if (!api || !inspectedPage) {
      setInspectUrl(null);
      return;
    }
    const controller = new AbortController();
    let cancelled = false;
    let objUrl: string | null = null;
    setInspectLoading(true);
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
        objUrl = url;
        setInspectUrl(url);
      })
      .catch(() => {
        if (!cancelled) setInspectUrl(null);
      })
      .finally(() => {
        if (!cancelled) setInspectLoading(false);
      });

    return () => {
      cancelled = true;
      controller.abort();
      if (objUrl) URL.revokeObjectURL(objUrl);
    };
  }, [api, inspectedPage?.id, inspectedPage?.revision, inspectMode]);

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
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [inspectedPage, inspectedIndex, pages]);

  const gridDensityClass =
    density === 'large' ? 'is-large' : density === 'compact' ? 'is-compact' : 'is-medium';

  return (
    <section className="hf-qa-lightbox" aria-label="QA Lightbox">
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

      <div className={`hf-qa-grid ${gridDensityClass}`}>
        {visible.map(({ page, index, status, stat }) => {
          const isCurrent = page.id === activePageId;
          const total = stat ? stat.total : page.bubbles;
          const done = stat ? stat.done : (page.translated ? total : 0);
          const hdKey = `${page.id}:${viewMode}:${page.revision}`;
          const imgSrc = hdUrls[hdKey] ?? thumbDataUrl(page.thumbnail);
          const pageNum = String(index + 1).padStart(2, '0');

          return (
            <article
              key={page.id}
              className={`hf-qa-card ${status === 'error' ? 'is-error' : ''} ${isCurrent ? 'is-active' : ''}`}
            >
              <div
                role="button"
                tabIndex={0}
                className="hf-qa-card-surface"
                onClick={() => onOpenPage(page.id)}
                onKeyDown={event => {
                  if (event.key === 'Enter' || event.key === ' ') {
                    event.preventDefault();
                    onOpenPage(page.id);
                  }
                }}
                aria-label={`Buka Halaman ${pageNum} di Typeset`}
              >
                <div className="hf-qa-thumb">
                  {imgSrc ? (
                    <img
                      loading="lazy"
                      decoding="async"
                      src={imgSrc}
                      alt={`Halaman ${pageNum}`}
                    />
                  ) : (
                    <div className="hf-qa-thumb-empty">
                      <ImagePlus size={22} strokeWidth={1.5} aria-hidden="true" />
                    </div>
                  )}

                  <span className={`hf-qa-page-pill ${isCurrent ? 'is-active' : ''}`}>
                    {pageNum}
                  </span>

                  <button
                    type="button"
                    className="hf-qa-zoom-btn"
                    aria-label={`Perbesar Halaman ${pageNum} resolusi penuh`}
                    title="Perbesar resolusi penuh (1:1)"
                    onClick={event => {
                      event.stopPropagation();
                      openInspector(page.id);
                    }}
                  >
                    <Maximize2 size={13} strokeWidth={1.75} aria-hidden="true" />
                  </button>

                  <div className="hf-qa-hover-meta">
                    <span>{page.width} × {page.height}</span>
                    <span>{done}/{total} balon</span>
                  </div>
                </div>

                <div className="hf-qa-card-foot">
                  <div className="hf-qa-card-meta">
                    <span className="hf-qa-card-label">Halaman {pageNum}</span>
                    <span className="hf-qa-card-sub" title={page.name}>
                      {total > 0 ? `${done}/${total} balon` : page.cleaned ? 'Sudah bersih' : 'Belum diproses'}
                    </span>
                  </div>

                  {status === 'approved' ? (
                    <span className="hf-qa-status-pill is-approved" aria-label="Siap">
                      <Check size={11} strokeWidth={2.25} aria-hidden="true" />
                      <span>Siap</span>
                    </span>
                  ) : status === 'error' ? (
                    <span className="hf-qa-status-pill is-error" aria-label="Overflow">
                      <AlertTriangle size={11} strokeWidth={2} aria-hidden="true" />
                      <span>{stat?.errors ?? 1}</span>
                    </span>
                  ) : (
                    <span className="hf-qa-status-pill is-check" aria-label="Perlu cek">
                      <span>Cek</span>
                    </span>
                  )}
                </div>
              </div>
            </article>
          );
        })}
      </div>

      {/* Full-Resolution 1:1 QA Inspector Modal */}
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
                <HfSegmented<QAViewMode>
                  value={inspectMode}
                  ariaLabel="Bandingkan lapisan halaman"
                  compact
                  options={[
                    { value: 'final', label: 'Final' },
                    { value: 'working', label: 'Clean' },
                    { value: 'original', label: 'Raw' },
                  ]}
                  onChange={setInspectMode}
                />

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
                {inspectUrl ? (
                  <img
                    src={inspectUrl}
                    alt={`Halaman ${inspectedIndex + 1} (${inspectMode})`}
                    className={`hf-qa-inspect-img ${inspectZoomFull ? 'is-full' : 'is-fit'}`}
                    onClick={() => setInspectZoomFull(z => !z)}
                  />
                ) : (
                  <img
                    src={
                      hdUrls[`${inspectedPage.id}:${inspectMode}:${inspectedPage.revision}`] ??
                      thumbDataUrl(inspectedPage.thumbnail) ??
                      ''
                    }
                    alt={`Memuat halaman ${inspectedIndex + 1}`}
                    className={`hf-qa-inspect-img is-fit ${inspectLoading ? 'is-loading' : ''}`}
                  />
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
