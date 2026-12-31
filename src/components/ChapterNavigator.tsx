import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Check,
  CheckSquare,
  GalleryVertical,
  List,
  Plus,
  Sparkles,
  Trash2,
  X,
} from 'lucide-react';
import { thumbDataUrl, type ChapterPage, type ChapterState } from '../api';
import { PAGE_DRAG_MIME } from '../utils/fileDrop';
import { HfSegmented } from './ui/HyperFlowControls';

export type PageRailStat = {
  total: number;
  done: number;
  errors: number;
  cleaned: boolean;
};

type RailFilter = 'all' | 'todo' | 'error';
type RailViewMode = 'list' | 'preview';

const RAIL_VIEW_STORAGE_KEY = 'yuchi-pages-rail-view-v1';

function loadRailViewMode(): RailViewMode {
  try {
    return localStorage.getItem(RAIL_VIEW_STORAGE_KEY) === 'preview' ? 'preview' : 'list';
  } catch {
    return 'list';
  }
}

function resolvePageMetrics(page: ChapterPage, stat?: PageRailStat) {
  const total = stat ? stat.total : page.bubbles;
  const done = stat ? stat.done : (page.translated ? total : 0);
  const errors = stat ? stat.errors : 0;
  const cleaned = stat ? stat.cleaned : Boolean(page.cleaned);
  const isDone = errors === 0 && ((total > 0 && done >= total) || (Boolean(page.translated) && total === 0));
  const hasError = errors > 0;
  const hasProgress = done > 0 || cleaned;
  const pct = isDone
    ? 100
    : total > 0
      ? Math.min(100, Math.round((done / total) * 100))
      : cleaned
        ? 45
        : 0;
  return { total, done, errors, cleaned, isDone, hasError, hasProgress, pct };
}

const ChapterPageRow = memo(function ChapterPageRow({
  page,
  index,
  stat,
  viewMode,
  isActive,
  isCurrentPage,
  isBusy,
  isSelected,
  isDragging,
  dropClass,
  canReorder,
  buttonDisabled,
  onDragStart,
  onDragOver,
  onDrop,
  onDragEnd,
  onContextMenu,
  onClick,
  onHover,
}: {
  page: ChapterPage;
  index: number;
  stat?: PageRailStat;
  viewMode: RailViewMode;
  isActive: boolean;
  isCurrentPage: boolean;
  isBusy: boolean;
  isSelected: boolean;
  isDragging: boolean;
  dropClass: string;
  canReorder: boolean;
  buttonDisabled: boolean;
  onDragStart: (event: React.DragEvent, pageId: string) => void;
  onDragOver: (event: React.DragEvent<HTMLDivElement>, pageId: string) => void;
  onDrop: (event: React.DragEvent<HTMLDivElement>, pageId: string) => void;
  onDragEnd: () => void;
  onContextMenu: (event: React.MouseEvent, page: ChapterPage, index: number) => void;
  onClick: (event: React.MouseEvent, pageId: string) => void;
  onHover?: (pageId: string) => void;
}) {
  const rowRef = useRef<HTMLDivElement>(null);
  const { total, done, errors, cleaned, isDone, hasError, pct } = resolvePageMetrics(page, stat);
  const pillText = hasError
    ? `${errors}!`
    : total > 0
      ? `${done}/${total}`
      : cleaned
        ? 'Clean'
        : null;
  const pillClass = hasError
    ? 'is-error'
    : isDone
      ? 'is-done'
      : 'is-progress';

  useEffect(() => {
    if (isActive && rowRef.current) {
      rowRef.current.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    }
  }, [isActive]);

  const isPreview = viewMode === 'preview';

  return (
    <div
      ref={rowRef}
      aria-busy={isBusy}
      data-selected={isSelected ? 'true' : undefined}
      draggable={canReorder}
      onPointerEnter={() => onHover?.(page.id)}
      onDragStart={event => onDragStart(event, page.id)}
      onDragOver={event => onDragOver(event, page.id)}
      onDrop={event => onDrop(event, page.id)}
      onDragEnd={onDragEnd}
      className={`chapter-page hf-rail-item ${isPreview ? 'is-preview-card' : 'is-list-card'} ${isActive ? 'active is-active' : ''} ${isDone ? 'is-done' : ''} ${hasError ? 'is-error' : ''} ${isSelected ? 'is-selected' : ''} ${isDragging ? 'is-dragging' : ''} ${dropClass}`.trim()}
      onContextMenu={event => onContextMenu(event, page, index)}
    >
      <button
        type="button"
        className="hf-rail-item-btn"
        disabled={buttonDisabled}
        aria-current={isCurrentPage ? 'page' : undefined}
        aria-label={`Open page ${index + 1}: ${page.name}`}
        title={`${page.name} (${page.width} × ${page.height}) · Drag untuk urutkan · Ctrl/Shift+Klik multi-pilih`}
        onClick={event => onClick(event, page.id)}
      >
        <div className="hf-rail-thumb">
          {page.thumbnail && (
            <img loading="lazy" decoding="async" src={thumbDataUrl(page.thumbnail) ?? undefined} alt="" />
          )}
          {isPreview && (
            <span className={`hf-preview-page-tag ${isActive ? 'is-active' : ''}`} aria-hidden="true">
              Page {index + 1}
            </span>
          )}
          {isSelected && (
            <span className="page-selected-badge" aria-hidden="true">
              <Check size={9} strokeWidth={3} />
            </span>
          )}
          {hasError ? (
            <span className="hf-thumb-status is-error" title={`${errors} overflow/error`} aria-hidden="true">
              <AlertTriangle size={8} strokeWidth={2.5} />
            </span>
          ) : isDone ? (
            <span className="hf-thumb-status is-done" title="Selesai" aria-hidden="true">
              <Check size={8} strokeWidth={3} />
            </span>
          ) : cleaned ? (
            <span className="hf-thumb-dot is-cleaned" title="Sudah dibersihkan" aria-hidden="true" />
          ) : null}
        </div>

        <div className="hf-rail-info">
          <div className="hf-rail-toprow">
            <span className="hf-rail-name">Page {index + 1}</span>
            {pillText && <span className={`hf-rail-pill ${pillClass}`}>{pillText}</span>}
          </div>
          {!isPreview && (
            <span className="hf-rail-filename" title={page.name}>
              {page.name}
            </span>
          )}
          {!isPreview && pct > 0 && (
            <div className="hf-rail-bar" aria-hidden="true">
              <div
                className={`hf-rail-bar-fill ${isDone ? 'is-done' : ''}`}
                style={{ width: `${pct}%` }}
              />
            </div>
          )}
        </div>
      </button>
    </div>
  );
});

export function ChapterNavigator({
  chapter,
  disabled,
  pendingPageId,
  processingPageId,
  selected,
  pageStats,
  onExpand,
  onPage,
  onHoverPage,
  onAdd,
  onSelected,
  onSetSelected,
  onDeletePage,
  onDeletePages,
  onReorderPages,
  onScanSelected,
}: {
  pendingPageId?: string | null;
  processingPageId?: string | null;
  chapter: ChapterState;
  selected: Set<string>;
  expanded: boolean;
  disabled: boolean;
  pageStats?: Record<string, PageRailStat>;
  onExpand: () => void;
  onCollapse?: () => void;
  onPage: (id: string) => void;
  onHoverPage?: (id: string) => void;
  onSelected: (id: string, checked: boolean) => void;
  onSetSelected?: (next: Set<string>) => void;
  onAdd: () => void;
  onFolder: () => void;
  onDeletePage?: (id: string) => void;
  onDeletePages?: (ids: string[]) => void;
  onReorderPages?: (ids: string[]) => void;
  onScanSelected?: () => void;
}) {
  const activeIndex = chapter.pages.findIndex(page => page.id === (pendingPageId ?? chapter.activePageId));
  const [filter, setFilter] = useState<RailFilter>('all');
  const [viewMode, setViewMode] = useState<RailViewMode>(() => loadRailViewMode());
  const toggleViewMode = useCallback(() => {
    setViewMode(prev => {
      const next: RailViewMode = prev === 'list' ? 'preview' : 'list';
      try {
        localStorage.setItem(RAIL_VIEW_STORAGE_KEY, next);
      } catch {}
      return next;
    });
  }, []);
  const [contextMenu, setContextMenu] = useState<{ id: string; index: number; name: string; x: number; y: number } | null>(null);
  const [draggedId, setDraggedId] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<{ id: string; position: 'before' | 'after' } | null>(null);
  const lastAnchorRef = useRef<string | null>(null);

  const counts = useMemo(() => {
    let todo = 0;
    let error = 0;
    let donePages = 0;
    for (const p of chapter.pages) {
      const m = resolvePageMetrics(p, pageStats?.[p.id]);
      if (m.hasError) error += 1;
      if (m.isDone) donePages += 1;
      else todo += 1;
    }
    const chapterPct = chapter.pages.length > 0 ? Math.round((donePages / chapter.pages.length) * 100) : 0;
    return { all: chapter.pages.length, todo, error, donePages, chapterPct };
  }, [chapter.pages, pageStats]);

  const filteredPages = useMemo(() => {
    return chapter.pages
      .map((page, index) => ({ page, index }))
      .filter(({ page }) => {
        if (filter === 'all') return true;
        const m = resolvePageMetrics(page, pageStats?.[page.id]);
        if (filter === 'error') return m.hasError;
        return !m.isDone;
      });
  }, [chapter.pages, filter, pageStats]);

  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') close();
    };
    window.addEventListener('click', close);
    window.addEventListener('blur', close);
    window.addEventListener('resize', close);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('click', close);
      window.removeEventListener('blur', close);
      window.removeEventListener('resize', close);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [contextMenu]);

  const applySelection = (next: Set<string>) => {
    if (onSetSelected) {
      onSetSelected(next);
      return;
    }
    for (const page of chapter.pages) {
      const want = next.has(page.id);
      if (want !== selected.has(page.id)) {
        onSelected(page.id, want);
      }
    }
  };

  const handlePageClick = (event: React.MouseEvent, pageId: string) => {
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      const next = new Set(selected);
      if (next.has(pageId)) next.delete(pageId);
      else next.add(pageId);
      lastAnchorRef.current = pageId;
      applySelection(next);
      return;
    }
    if (event.shiftKey) {
      event.preventDefault();
      const ids = chapter.pages.map(p => p.id);
      const fallbackAnchor = chapter.activePageId && ids.includes(chapter.activePageId) ? chapter.activePageId : pageId;
      const anchorId = lastAnchorRef.current && ids.includes(lastAnchorRef.current) ? lastAnchorRef.current : fallbackAnchor;
      const a = ids.indexOf(anchorId);
      const b = ids.indexOf(pageId);
      if (a >= 0 && b >= 0) {
        const start = Math.min(a, b);
        const end = Math.max(a, b);
        const rangeIds = ids.slice(start, end + 1);
        applySelection(new Set(rangeIds));
      }
      return;
    }
    lastAnchorRef.current = pageId;
    if (selected.size > 0) {
      applySelection(new Set());
    }
    onPage(pageId);
  };

  const movePageByOffset = (pageId: string, delta: -1 | 1) => {
    if (!onReorderPages) return;
    const ids = chapter.pages.map(p => p.id);
    const idx = ids.indexOf(pageId);
    const targetIdx = idx + delta;
    if (idx < 0 || targetIdx < 0 || targetIdx >= ids.length) return;
    const nextIds = [...ids];
    const [moved] = nextIds.splice(idx, 1);
    nextIds.splice(targetIdx, 0, moved);
    onReorderPages(nextIds);
  };

  const canReorder = !disabled && chapter.pages.length > 1 && Boolean(onReorderPages) && filter === 'all';
  const selectedIds = chapter.pages.filter(p => selected.has(p.id)).map(p => p.id);
  const hasBatchTargetInMenu = contextMenu ? selectedIds.length > 1 && selected.has(contextMenu.id) : false;

  const canReorderRef = useRef(canReorder);
  canReorderRef.current = canReorder;
  const draggedIdRef = useRef(draggedId);
  draggedIdRef.current = draggedId;
  const dropTargetRef = useRef(dropTarget);
  dropTargetRef.current = dropTarget;
  const chapterRef = useRef(chapter);
  chapterRef.current = chapter;
  const onReorderRef = useRef(onReorderPages);
  onReorderRef.current = onReorderPages;
  const handlePageClickRef = useRef(handlePageClick);
  handlePageClickRef.current = handlePageClick;
  const hasContextActionsRef = useRef(false);
  hasContextActionsRef.current = Boolean(onDeletePage || onDeletePages || onReorderPages);

  const onRowDragStart = useCallback((event: React.DragEvent, pageId: string) => {
    if (!canReorderRef.current) return;
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData(PAGE_DRAG_MIME, pageId);
    event.dataTransfer.setData('text/plain', pageId);
    setDraggedId(pageId);
  }, []);

  const onRowDragOver = useCallback((event: React.DragEvent<HTMLDivElement>, pageId: string) => {
    const src = draggedIdRef.current;
    if (!src || src === pageId || !canReorderRef.current) return;
    event.preventDefault();
    event.stopPropagation();
    event.dataTransfer.dropEffect = 'move';
    const rect = event.currentTarget.getBoundingClientRect();
    const pos: 'before' | 'after' = event.clientY < rect.top + rect.height / 2 ? 'before' : 'after';
    const cur = dropTargetRef.current;
    if (cur?.id !== pageId || cur.position !== pos) {
      setDropTarget({ id: pageId, position: pos });
    }
  }, []);

  const onRowDrop = useCallback((event: React.DragEvent<HTMLDivElement>, pageId: string) => {
    const srcId = draggedIdRef.current;
    if (!srcId || !canReorderRef.current) return;
    event.preventDefault();
    event.stopPropagation();
    const curDrop = dropTargetRef.current;
    const pos = curDrop?.id === pageId ? curDrop.position : 'after';
    setDraggedId(null);
    setDropTarget(null);
    if (srcId === pageId) return;
    const ids = chapterRef.current.pages.map(p => p.id);
    const remaining = ids.filter(id => id !== srcId);
    const targetIndex = remaining.indexOf(pageId);
    if (targetIndex < 0) return;
    const insertIndex = pos === 'before' ? targetIndex : targetIndex + 1;
    remaining.splice(insertIndex, 0, srcId);
    if (remaining.some((id, idx) => id !== ids[idx])) {
      onReorderRef.current?.(remaining);
    }
  }, []);

  const onRowDragEnd = useCallback(() => {
    setDraggedId(null);
    setDropTarget(null);
  }, []);

  const onRowContextMenu = useCallback((event: React.MouseEvent, page: ChapterPage, index: number) => {
    if (!hasContextActionsRef.current) return;
    event.preventDefault();
    event.stopPropagation();
    const maxW = typeof window !== 'undefined' ? window.innerWidth - 208 : event.clientX;
    const maxH = typeof window !== 'undefined' ? window.innerHeight - 170 : event.clientY;
    setContextMenu({
      id: page.id,
      index: index + 1,
      name: page.name,
      x: Math.max(8, Math.min(event.clientX, maxW)),
      y: Math.max(8, Math.min(event.clientY, maxH)),
    });
  }, []);

  const onRowClick = useCallback((event: React.MouseEvent, pageId: string) => {
    handlePageClickRef.current(event, pageId);
  }, []);

  return (
    <aside className="chapter-navigator hf-page-rail" aria-label="Page Strip">
      <div className="hf-rail-header">
        <button
          type="button"
          className="hf-rail-title"
          onClick={onExpand}
          title="Drag halaman untuk urutkan · Ctrl/Shift+Klik multi-pilih"
        >
          <span>PAGES</span>
          <span className="hf-rail-counter">({activeIndex >= 0 ? activeIndex + 1 : 1}/{chapter.pages.length})</span>
        </button>
        <div className="hf-rail-meta">
          <button
            type="button"
            className="hf-rail-add"
            disabled={disabled}
            onClick={onAdd}
            aria-label="Tambah halaman"
            title="Tambah gambar, arsip (.cbz/.zip), atau PDF"
          >
            <Plus size={13} strokeWidth={1.8} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="hf-rail-add"
            onClick={toggleViewMode}
            aria-label={viewMode === 'list' ? 'Tampilan pratinjau besar' : 'Tampilan daftar ringkas'}
            title={viewMode === 'list' ? 'Ubah ke tampilan pratinjau besar' : 'Ubah ke tampilan daftar ringkas'}
          >
            {viewMode === 'list' ? (
              <GalleryVertical size={13} strokeWidth={1.75} aria-hidden="true" />
            ) : (
              <List size={14} strokeWidth={1.85} aria-hidden="true" />
            )}
          </button>
        </div>
      </div>

      <div className="hf-rail-chapter-progress" title={`Progres chapter: ${counts.donePages}/${counts.all} halaman selesai`}>
        <div className="hf-rail-chapter-progress-fill" style={{ width: `${counts.chapterPct}%` }} />
      </div>

      <div className="hf-rail-filter-wrap">
        <HfSegmented<RailFilter>
          value={filter}
          ariaLabel="Filter pages"
          compact
          options={[
            { value: 'all', label: `All ${counts.all}` },
            { value: 'todo', label: `Todo ${counts.todo}` },
            {
              value: 'error',
              label: (
                <>
                  <AlertTriangle
                    size={11}
                    strokeWidth={1.75}
                    style={{ color: counts.error > 0 ? 'var(--status-error)' : 'var(--text-muted)' }}
                    aria-hidden="true"
                  />
                  <span>{counts.error}</span>
                </>
              ),
              title: 'Halaman dengan overflow atau error',
            },
          ]}
          onChange={setFilter}
        />
      </div>

      {selectedIds.length > 0 && (
        <div className="chapter-selection-bar" role="region" aria-label="Selected pages actions">
          <span className="chapter-selection-count">{selectedIds.length} selected</span>
          <div className="chapter-selection-actions">
            {onScanSelected && (
              <button
                type="button"
                className="chapter-sel-btn"
                disabled={disabled}
                onClick={onScanSelected}
                title="Scan & Clean selected pages"
              >
                Scan
              </button>
            )}
            {(onDeletePages || onDeletePage) && (
              <button
                type="button"
                className="chapter-sel-btn is-danger"
                disabled={disabled || selectedIds.length >= chapter.pages.length}
                onClick={() => {
                  if (onDeletePages) onDeletePages(selectedIds);
                  else if (selectedIds.length === 1 && onDeletePage) onDeletePage(selectedIds[0]);
                }}
                title={
                  selectedIds.length >= chapter.pages.length
                    ? 'Minimal 1 halaman harus tersisa'
                    : `Hapus ${selectedIds.length} halaman terpilih`
                }
              >
                Delete
              </button>
            )}
            <button
              type="button"
              className="chapter-sel-clear"
              aria-label="Clear page selection"
              title="Clear selection"
              onClick={() => applySelection(new Set())}
            >
              <X size={11} aria-hidden="true" />
            </button>
          </div>
        </div>
      )}

      <div
        key={viewMode}
        className="chapter-pages hf-rail-list yw-tab-pane"
        onScroll={() => { if (contextMenu) setContextMenu(null); }}
      >
        {filteredPages.length === 0 ? (
          <div style={{ padding: '20px 8px', textAlign: 'center', fontSize: 12, color: 'var(--text-muted)' }}>
            {filter === 'error' ? 'No errors across pages' : 'All pages completed'}
          </div>
        ) : (
          filteredPages.map(({ page, index }) => {
            const isActive = (pendingPageId ?? chapter.activePageId) === page.id;
            const isBusy = processingPageId === page.id || pendingPageId === page.id;
            const isSelected = selected.has(page.id);
            const isDragging = draggedId === page.id;
            const dropClass = dropTarget?.id === page.id ? (dropTarget.position === 'before' ? 'drop-before' : 'drop-after') : '';
            return (
              <ChapterPageRow
                key={page.id}
                page={page}
                index={index}
                stat={pageStats?.[page.id]}
                viewMode={viewMode}
                isActive={isActive}
                isCurrentPage={chapter.activePageId === page.id}
                isBusy={isBusy}
                isSelected={isSelected}
                isDragging={isDragging}
                dropClass={dropClass}
                canReorder={canReorder}
                buttonDisabled={disabled && !pendingPageId}
                onDragStart={onRowDragStart}
                onDragOver={onRowDragOver}
                onDrop={onRowDrop}
                onDragEnd={onRowDragEnd}
                onContextMenu={onRowContextMenu}
                onClick={onRowClick}
                onHover={onHoverPage}
              />
            );
          })
        )}
      </div>

      {contextMenu && (
        <div
          className="page-context-menu"
          role="menu"
          aria-label={`Page ${contextMenu.index} menu`}
          style={{ left: contextMenu.x, top: contextMenu.y }}
          onClick={event => event.stopPropagation()}
        >
          <div className="page-context-menu-header" title={contextMenu.name}>
            {hasBatchTargetInMenu
              ? `${selectedIds.length} Halaman Terpilih`
              : `Page ${contextMenu.index} · ${contextMenu.name}`}
          </div>
          {hasBatchTargetInMenu ? (
            <>
              {onScanSelected && (
                <button
                  type="button"
                  role="menuitem"
                  className="page-context-menu-item"
                  disabled={disabled}
                  onClick={() => {
                    setContextMenu(null);
                    onScanSelected();
                  }}
                >
                  <Sparkles size={13} aria-hidden="true" />
                  <span>Scan {selectedIds.length} Page Terpilih</span>
                </button>
              )}
              {onDeletePages && (
                <button
                  type="button"
                  role="menuitem"
                  className="page-context-menu-delete"
                  disabled={disabled || selectedIds.length >= chapter.pages.length}
                  title={selectedIds.length >= chapter.pages.length ? 'Minimal 1 halaman harus tersisa' : 'Hapus semua halaman terpilih'}
                  onClick={() => {
                    const targets = [...selectedIds];
                    setContextMenu(null);
                    onDeletePages(targets);
                  }}
                >
                  <Trash2 size={13} aria-hidden="true" />
                  <span>Hapus {selectedIds.length} Page Terpilih</span>
                </button>
              )}
            </>
          ) : (
            <>
              <button
                type="button"
                role="menuitem"
                className="page-context-menu-item"
                onClick={() => {
                  const id = contextMenu.id;
                  const next = new Set(selected);
                  if (next.has(id)) next.delete(id);
                  else next.add(id);
                  lastAnchorRef.current = id;
                  setContextMenu(null);
                  applySelection(next);
                }}
              >
                <CheckSquare size={13} aria-hidden="true" />
                <span>{selected.has(contextMenu.id) ? 'Batalkan Pilihan' : 'Pilih Halaman Ini'}</span>
              </button>
              {onReorderPages && (
                <>
                  <button
                    type="button"
                    role="menuitem"
                    className="page-context-menu-item"
                    disabled={disabled || contextMenu.index <= 1}
                    onClick={() => {
                      const id = contextMenu.id;
                      setContextMenu(null);
                      movePageByOffset(id, -1);
                    }}
                  >
                    <ArrowUp size={13} aria-hidden="true" />
                    <span>Pindah ke Atas</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="page-context-menu-item"
                    disabled={disabled || contextMenu.index >= chapter.pages.length}
                    onClick={() => {
                      const id = contextMenu.id;
                      setContextMenu(null);
                      movePageByOffset(id, 1);
                    }}
                  >
                    <ArrowDown size={13} aria-hidden="true" />
                    <span>Pindah ke Bawah</span>
                  </button>
                </>
              )}
              {onDeletePage && (
                <button
                  type="button"
                  role="menuitem"
                  className="page-context-menu-delete"
                  disabled={disabled || chapter.pages.length <= 1}
                  title={chapter.pages.length <= 1 ? 'Minimal 1 halaman harus tersisa' : 'Hapus halaman ini dari chapter'}
                  onClick={() => {
                    const id = contextMenu.id;
                    setContextMenu(null);
                    onDeletePage(id);
                  }}
                >
                  <Trash2 size={13} aria-hidden="true" />
                  <span>Hapus Page</span>
                </button>
              )}
            </>
          )}
        </div>
      )}
    </aside>
  );
}
