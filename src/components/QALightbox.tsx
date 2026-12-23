import { useMemo, useState } from 'react';
import { AlertTriangle, Check, Download, ImagePlus } from 'lucide-react';
import type { ChapterPage, ChapterQaReport, QaOverflowIssue } from '../api';
import type { PageRailStat } from './ChapterNavigator';
import { HfButton, HfSegmented } from './ui/HyperFlowControls';

type QAFilter = 'all' | 'approved' | 'check' | 'error';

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
  pages,
  activePageId,
  pageStats,
  qaReport,
  disabled,
  onOpenPage,
  onJumpIssue,
  onExportChapter,
}: {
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

  return (
    <section className="hf-qa-lightbox" aria-label="QA Lightbox">
      <div className="hf-qa-header">
        <div className="hf-qa-header-left">
          <h1 className="hf-qa-title">QA Lightbox</h1>
          <HfSegmented<QAFilter>
            value={filter}
            ariaLabel="Filter QA pages"
            compact
            options={[
              { value: 'all', label: `All ${counts.all}` },
              { value: 'approved', label: `Approved ${counts.approved}` },
              { value: 'check', label: `Check ${counts.check}` },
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

        {/* Strictly 1 Primary Vermilion CTA on QA screen */}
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

      {qaReport && qaReport.issues.length > 0 && (
        <div
          role="region"
          aria-label="Overflow lintas halaman"
          style={{
            margin: '0 24px 16px',
            padding: '10px 14px',
            borderRadius: 10,
            border: '1px solid rgba(255, 59, 48, 0.32)',
            background: 'rgba(255, 59, 48, 0.08)',
            display: 'flex',
            flexDirection: 'column',
            gap: 8,
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 12, fontWeight: 600, color: 'var(--status-error)' }}>
            <AlertTriangle size={14} strokeWidth={2} aria-hidden="true" />
            <span>{qaReport.totalOverflow} bubble overflow terdeteksi lintas halaman</span>
          </div>
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
            {qaReport.issues.map(issue => (
              <button
                key={`${issue.pageId}:${issue.dialogueId}`}
                type="button"
                disabled={disabled}
                title={`${issue.reason} (${issue.effectiveSize} px)`}
                onClick={() => (onJumpIssue ? onJumpIssue(issue) : onOpenPage(issue.pageId))}
                style={{
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: 6,
                  padding: '4px 10px',
                  borderRadius: 999,
                  border: '1px solid rgba(255, 59, 48, 0.4)',
                  background: 'var(--bg-elevated)',
                  color: 'var(--text-primary)',
                  fontSize: 11,
                  cursor: 'pointer',
                  maxWidth: 320,
                }}
              >
                <span style={{ fontFamily: 'var(--font-mono)', fontWeight: 600, color: 'var(--status-error)' }}>
                  Hal. {String(issue.pageIndex + 1).padStart(2, '0')} · {issue.label}
                </span>
                <span className="truncate" style={{ color: 'var(--text-secondary)' }}>
                  {issue.text}
                </span>
              </button>
            ))}
          </div>
        </div>
      )}

      <div className="hf-qa-grid">
        {visible.map(({ page, index, status, stat }) => {
          const isCurrent = page.id === activePageId;
          const total = stat ? stat.total : page.bubbles;
          const done = stat ? stat.done : (page.translated ? total : 0);
          return (
            <button
              key={page.id}
              type="button"
              className={`hf-qa-card ${status === 'error' ? 'is-error' : ''}`}
              style={isCurrent ? { boxShadow: 'inset 0 0 0 1.5px var(--ring-page-active)' } : undefined}
              onClick={() => onOpenPage(page.id)}
              aria-label={`Inspect Page ${String(index + 1).padStart(2, '0')} in Typeset`}
            >
              <div className="hf-qa-thumb">
                {page.thumbnail ? (
                  <img loading="lazy" decoding="async" src={`data:image/png;base64,${page.thumbnail}`} alt="" />
                ) : (
                  <ImagePlus size={20} strokeWidth={1.5} style={{ color: 'var(--text-muted)' }} />
                )}
                <div className="hf-qa-hover-meta">
                  {page.width} × {page.height} · {done}/{total} bubbles
                </div>
              </div>

              <div className="hf-qa-card-foot">
                <span>Page {String(index + 1).padStart(2, '0')}</span>
                {status === 'approved' ? (
                  <Check size={14} strokeWidth={2} style={{ color: 'var(--status-ok)' }} aria-label="Approved" />
                ) : status === 'error' ? (
                  <span style={{ display: 'inline-flex', alignItems: 'center', gap: 4, fontSize: 11, color: 'var(--status-error)', fontWeight: 600 }}>
                    <AlertTriangle size={13} strokeWidth={1.75} aria-label="Overflow" />
                    <span>{stat?.errors ?? 1}</span>
                  </span>
                ) : (
                  <span
                    aria-label="Needs check"
                    style={{
                      width: 7,
                      height: 7,
                      borderRadius: '50%',
                      background: 'var(--status-warn)',
                      display: 'inline-block',
                    }}
                  />
                )}
              </div>
            </button>
          );
        })}
      </div>
    </section>
  );
}
