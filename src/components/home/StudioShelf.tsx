import React, { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import {
  AlertTriangle,
  ArrowUpRight,
  BookOpen,
  CheckCircle2,
  Clock,
  ExternalLink,
  FileImage,
  FolderOpen,
  LayoutGrid,
  List,
  MoreHorizontal,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import { getProjectOpenTargets, resolveCoverUrl, type MangaProject } from '../../utils/recentProjectsStorage';
import { ConfirmDialog } from '../settings/SettingsPrimitives';

export type ShelfFilter = 'all' | 'progress' | 'done';
export type ShelfSortMode = 'recent' | 'name';
export type ShelfViewMode = 'grid' | 'list';

export interface StudioShelfProps {
  projects: MangaProject[];
  activeProjectId?: string | null;
  mode: 'home' | 'chapters';
  loading?: boolean;
  filter: ShelfFilter;
  onFilterChange: (next: ShelfFilter) => void;
  sortMode: ShelfSortMode;
  onSortModeChange: (next: ShelfSortMode) => void;
  viewMode: ShelfViewMode;
  onViewModeChange: (next: ShelfViewMode) => void;
  searchQuery: string;
  onSearchQueryChange: (next: string) => void;
  searchInputRef?: RefObject<HTMLInputElement | null>;
  onOpenProject: (project: MangaProject) => void;
  onRevealInFolder: (project: MangaProject) => void;
  onRelocateProject: (project: MangaProject) => void;
  onRelocateFile?: (project: MangaProject) => void;
  onRemoveProject: (project: MangaProject) => void;
}

export function formatIndonesianAge(label?: string, timestamp?: number): string {
  if (timestamp && Number.isFinite(timestamp)) {
    const diffSec = Math.max(0, Math.floor((Date.now() - timestamp) / 1000));
    if (diffSec < 60) return 'Baru saja';
    const diffMin = Math.floor(diffSec / 60);
    if (diffMin < 60) return `${diffMin} mnt lalu`;
    const diffHours = Math.floor(diffMin / 60);
    if (diffHours < 24) return `${diffHours} jam lalu`;
    const diffDays = Math.floor(diffHours / 24);
    if (diffDays === 1) return 'Kemarin';
    if (diffDays < 30) return `${diffDays} hari lalu`;
    return new Date(timestamp).toLocaleDateString('id-ID', { day: 'numeric', month: 'short' });
  }
  const raw = (label || '').trim();
  if (!raw) return '';
  if (/^just now$/i.test(raw)) return 'Baru saja';
  if (/^yesterday$/i.test(raw)) return 'Kemarin';
  const days = /^(\d+)\s+days?\s+ago$/i.exec(raw);
  if (days) return `${days[1]} hari lalu`;
  const hours = /^(\d+)\s+hours?\s+ago$/i.exec(raw);
  if (hours) return `${hours[1]} jam lalu`;
  const mins = /^(\d+)\s+mins?\s+ago$/i.exec(raw);
  if (mins) return `${mins[1]} mnt lalu`;
  return raw;
}

export function getProjectProgressData(project: MangaProject): {
  hasProgress: boolean;
  completedPages: number;
  pagesCount: number;
  percent: number;
  isDone: boolean;
} {
  const pagesCount = Math.max(0, Number(project.pagesCount) || 0);
  const rawPct = Math.max(0, Math.min(100, Number(project.progressPercent) || 0));
  const hasExplicitCompleted = typeof project.completedPages === 'number' && Number.isFinite(project.completedPages);
  const isDone = !project.isMissing && (project.status === 'approved' || rawPct >= 100);

  if (pagesCount <= 0) {
    return { hasProgress: false, completedPages: 0, pagesCount: 0, percent: 0, isDone };
  }

  let completedPages = 0;
  if (isDone) {
    completedPages = pagesCount;
  } else if (hasExplicitCompleted && project.completedPages > 0) {
    completedPages = Math.min(pagesCount, Math.max(0, Math.round(project.completedPages)));
  } else if (rawPct > 0) {
    completedPages = Math.min(pagesCount, Math.round((rawPct / 100) * pagesCount));
  }

  const percent = isDone
    ? 100
    : completedPages > 0
      ? Math.min(100, Math.round((completedPages / pagesCount) * 100))
      : rawPct;

  const hasProgress = hasExplicitCompleted || rawPct > 0 || isDone;
  return { hasProgress, completedPages, pagesCount, percent, isDone };
}

function getStatusInfo(project: MangaProject, isDone: boolean, percent: number): {
  tone: 'missing' | 'done' | 'progress' | 'ready';
  label: string;
} {
  if (project.isMissing) return { tone: 'missing', label: 'Berkas hilang' };
  if (isDone) return { tone: 'done', label: 'Selesai' };
  if (percent > 0 || project.status === 'in_progress') return { tone: 'progress', label: 'Berjalan' };
  return { tone: 'ready', label: 'Siap' };
}

function StatusIcon({ tone }: { tone: 'missing' | 'done' | 'progress' | 'ready' }) {
  switch (tone) {
    case 'missing':
      return <AlertTriangle size={12} strokeWidth={1.8} aria-hidden="true" />;
    case 'done':
      return <CheckCircle2 size={12} strokeWidth={1.8} aria-hidden="true" />;
    case 'progress':
      return <Clock size={12} strokeWidth={1.8} aria-hidden="true" />;
    default:
      return <BookOpen size={12} strokeWidth={1.8} aria-hidden="true" />;
  }
}

function ShelfActionMenu({
  project,
  onOpen,
  onReveal,
  onRequestRemove,
}: {
  project: MangaProject;
  onOpen: () => void;
  onReveal: () => void;
  onRequestRemove: () => void;
}) {
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <button
          type="button"
          className="yh-card-menu-btn"
          aria-label={`Menu aksi ${project.seriesTitle}`}
          onClick={event => event.stopPropagation()}
        >
          <MoreHorizontal size={16} strokeWidth={1.65} aria-hidden="true" />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          className="yh-menu-content"
          sideOffset={6}
          align="end"
          onClick={event => event.stopPropagation()}
        >
          <DropdownMenu.Item className="yh-menu-item" onSelect={onOpen}>
            <FolderOpen size={14} strokeWidth={1.65} aria-hidden="true" />
            <span>Buka</span>
          </DropdownMenu.Item>
          <DropdownMenu.Item
            className="yh-menu-item"
            disabled={!project.folderPath}
            onSelect={onReveal}
          >
            <ExternalLink size={14} strokeWidth={1.65} aria-hidden="true" />
            <span>Tampilkan di folder</span>
          </DropdownMenu.Item>
          <DropdownMenu.Separator className="yh-menu-sep" />
          <DropdownMenu.Item className="yh-menu-item is-danger" onSelect={onRequestRemove}>
            <Trash2 size={14} strokeWidth={1.65} aria-hidden="true" />
            <span>Hapus dari rak</span>
          </DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

export const StudioShelf: React.FC<StudioShelfProps> = ({
  projects,
  activeProjectId,
  mode,
  loading = false,
  filter,
  onFilterChange,
  sortMode,
  onSortModeChange,
  viewMode,
  onViewModeChange,
  searchQuery,
  onSearchQueryChange,
  searchInputRef,
  onOpenProject,
  onRevealInFolder,
  onRelocateProject,
  onRelocateFile,
  onRemoveProject,
}) => {
  const [missingPromptProject, setMissingPromptProject] = useState<MangaProject | null>(null);
  const [confirmDeleteProject, setConfirmDeleteProject] = useState<MangaProject | null>(null);
  const [failedCovers, setFailedCovers] = useState<Record<string, boolean>>({});
  const [contextMenu, setContextMenu] = useState<{
    project: MangaProject;
    x: number;
    y: number;
  } | null>(null);
  const contextMenuRef = useRef<HTMLDivElement>(null);
  const filterBtnRefs = useRef<Array<HTMLButtonElement | null>>([]);

  // Close right-click context menu on outside click, Escape, or scroll
  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    const onPointerDown = (event: PointerEvent) => {
      if (contextMenuRef.current?.contains(event.target as Node)) return;
      close();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        close();
      }
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('scroll', close, true);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('scroll', close, true);
    };
  }, [contextMenu]);

  // Close missing dialog on Escape
  useEffect(() => {
    if (!missingPromptProject) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        setMissingPromptProject(null);
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [missingPromptProject]);

  const searchFilteredProjects = useMemo(() => {
    const q = mode === 'chapters' ? searchQuery.trim().toLowerCase() : '';
    if (!q) return projects;
    return projects.filter(project => {
      const hay = `${project.seriesTitle} ${project.chapterTitle} ${project.folderPath}`.toLowerCase();
      return hay.includes(q);
    });
  }, [projects, mode, searchQuery]);

  const filterCounts = useMemo(() => {
    let done = 0;
    let progress = 0;
    for (const p of searchFilteredProjects) {
      const { isDone } = getProjectProgressData(p);
      if (isDone) done++;
      else progress++;
    }
    return { all: searchFilteredProjects.length, progress, done };
  }, [searchFilteredProjects]);

  const visibleProjects = useMemo(() => {
    const filtered = searchFilteredProjects.filter(project => {
      const { isDone } = getProjectProgressData(project);
      if (filter === 'done') return isDone;
      if (filter === 'progress') return !isDone;
      return true;
    });

    const sorted = [...filtered].sort((a, b) => {
      if (sortMode === 'name') {
        return a.seriesTitle.localeCompare(b.seriesTitle, 'id', { numeric: true, sensitivity: 'base' });
      }
      return (b.lastEditedTimestamp || 0) - (a.lastEditedTimestamp || 0);
    });

    return sorted;
  }, [searchFilteredProjects, filter, sortMode]);

  const handleCardActivate = (project: MangaProject) => {
    if (activeProjectId && project.id === activeProjectId) {
      onOpenProject(project);
      return;
    }
    const target = getProjectOpenTargets(project);
    if (project.isMissing || target.mode === 'none') {
      setMissingPromptProject(project);
      return;
    }
    onOpenProject(project);
  };

  const handleCardContextMenu = (event: React.MouseEvent, project: MangaProject) => {
    event.preventDefault();
    event.stopPropagation();
    const menuW = 204;
    const menuH = 148;
    const vw = window.innerWidth || 1280;
    const vh = window.innerHeight || 800;
    const x = Math.max(8, Math.min(event.clientX, vw - menuW - 8));
    const y = Math.max(8, Math.min(event.clientY, vh - menuH - 8));
    setContextMenu({ project, x, y });
  };

  const filterTabs: ReadonlyArray<{ value: ShelfFilter; label: string; count: number }> = [
    { value: 'all', label: 'Semua', count: filterCounts.all },
    { value: 'progress', label: 'Berjalan', count: filterCounts.progress },
    { value: 'done', label: 'Selesai', count: filterCounts.done },
  ];

  const handleFilterKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>, idx: number) => {
    let nextIdx: number | null = null;
    if (event.key === 'ArrowRight') nextIdx = (idx + 1) % filterTabs.length;
    else if (event.key === 'ArrowLeft') nextIdx = (idx - 1 + filterTabs.length) % filterTabs.length;
    else if (event.key === 'Home') nextIdx = 0;
    else if (event.key === 'End') nextIdx = filterTabs.length - 1;
    if (nextIdx !== null) {
      event.preventDefault();
      onFilterChange(filterTabs[nextIdx].value);
      filterBtnRefs.current[nextIdx]?.focus();
    }
  };

  const markCoverFailed = (id: string) => {
    setFailedCovers(prev => (prev[id] ? prev : { ...prev, [id]: true }));
  };

  const hasFilterOrSearch = filter !== 'all' || (mode === 'chapters' && searchQuery.trim().length > 0);

  return (
    <section className="yh-shelf-section" aria-label={mode === 'chapters' ? 'Semua bab' : 'Rak studio'}>
      <div className="yh-shelf-header">
        <div className="yh-shelf-title-wrap">
          <h2 className="yh-shelf-title">{mode === 'chapters' ? 'Semua bab' : 'Rak studio'}</h2>
          <span className="yh-shelf-total" aria-label={`${visibleProjects.length} bab ditampilkan`}>
            {visibleProjects.length} bab
          </span>
        </div>

        <div className="yh-shelf-controls">
          {mode === 'chapters' && (
            <div className="yh-shelf-search">
              <Search size={14} strokeWidth={1.65} aria-hidden="true" />
              <input
                ref={searchInputRef}
                type="text"
                value={searchQuery}
                onChange={event => onSearchQueryChange(event.target.value)}
                placeholder="Cari bab..."
                aria-label="Cari di semua bab"
              />
              {searchQuery && (
                <button
                  type="button"
                  className="yh-shelf-search-clear"
                  aria-label="Bersihkan pencarian"
                  onClick={() => onSearchQueryChange('')}
                >
                  <X size={14} strokeWidth={1.65} aria-hidden="true" />
                </button>
              )}
            </div>
          )}

          <div className="yh-filter-group" role="tablist" aria-label="Filter status bab">
            {filterTabs.map((tab, idx) => {
              const active = filter === tab.value;
              return (
                <button
                  key={tab.value}
                  ref={el => {
                    filterBtnRefs.current[idx] = el;
                  }}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  tabIndex={active ? 0 : -1}
                  className={`yh-filter-btn ${active ? 'is-active' : ''}`.trim()}
                  onClick={() => onFilterChange(tab.value)}
                  onKeyDown={event => handleFilterKeyDown(event, idx)}
                >
                  <span>{tab.label}</span>
                  <span className="yh-filter-count">{tab.count}</span>
                </button>
              );
            })}
          </div>

          <div className="yh-sort-group" role="group" aria-label="Urutkan bab">
            <button
              type="button"
              className={`yh-sort-btn ${sortMode === 'recent' ? 'is-active' : ''}`.trim()}
              aria-pressed={sortMode === 'recent'}
              onClick={() => onSortModeChange('recent')}
            >
              Terbaru
            </button>
            <button
              type="button"
              className={`yh-sort-btn ${sortMode === 'name' ? 'is-active' : ''}`.trim()}
              aria-pressed={sortMode === 'name'}
              onClick={() => onSortModeChange('name')}
            >
              Nama
            </button>
          </div>

          <div className="yh-view-toggle" role="group" aria-label="Mode tampilan rak">
            <button
              type="button"
              className={`yh-view-btn ${viewMode === 'grid' ? 'is-active' : ''}`.trim()}
              aria-label="Tampilan grid"
              aria-pressed={viewMode === 'grid'}
              onClick={() => onViewModeChange('grid')}
            >
              <LayoutGrid size={15} strokeWidth={1.65} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={`yh-view-btn ${viewMode === 'list' ? 'is-active' : ''}`.trim()}
              aria-label="Tampilan daftar"
              aria-pressed={viewMode === 'list'}
              onClick={() => onViewModeChange('list')}
            >
              <List size={15} strokeWidth={1.65} aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>

      {loading && visibleProjects.length === 0 ? (
        <div className="yh-shelf-grid" aria-busy="true" aria-label="Memuat daftar bab">
          {[0, 1, 2, 3].map(idx => (
            <div key={idx} className="yh-skeleton-card">
              <div className="yh-skeleton-cover" />
              <div className="yh-skeleton-body">
                <div className="yh-skeleton-line" />
                <div className="yh-skeleton-line is-short" />
              </div>
            </div>
          ))}
        </div>
      ) : visibleProjects.length === 0 ? (
        <div className="yh-filter-empty" role="status">
          <BookOpen size={22} strokeWidth={1.5} aria-hidden="true" />
          <span>
            {projects.length === 0
              ? 'Belum ada bab tersimpan di Rak Studio.'
              : 'Tidak ada bab yang cocok dengan filter atau pencarian saat ini.'}
          </span>
          {hasFilterOrSearch && (
            <button
              type="button"
              className="yh-btn yh-btn-secondary"
              onClick={() => {
                onFilterChange('all');
                onSearchQueryChange('');
              }}
            >
              Reset filter
            </button>
          )}
        </div>
      ) : viewMode === 'grid' ? (
        <div className="yh-shelf-grid">
          {visibleProjects.map(project => {
            const coverUrl = !failedCovers[project.id] ? resolveCoverUrl(project.coverImage) : null;
            const age = formatIndonesianAge(project.lastEdited, project.lastEditedTimestamp);
            const prog = getProjectProgressData(project);
            const status = getStatusInfo(project, prog.isDone, prog.percent);
            return (
              <article
                key={project.id}
                className={`yh-chapter-card ${project.isMissing ? 'is-missing' : ''}`.trim()}
                onContextMenu={event => handleCardContextMenu(event, project)}
              >
                <div className="yh-card-menu-wrap">
                  <ShelfActionMenu
                    project={project}
                    onOpen={() => handleCardActivate(project)}
                    onReveal={() => onRevealInFolder(project)}
                    onRequestRemove={() => setConfirmDeleteProject(project)}
                  />
                </div>

                <button
                  type="button"
                  className="yh-card-trigger"
                  aria-label={`Buka ${project.seriesTitle}, ${prog.pagesCount > 0 ? `${prog.pagesCount} halaman, ` : ''}${status.label}`}
                  onClick={() => handleCardActivate(project)}
                >
                  <div className="yh-cover-frame">
                    {coverUrl ? (
                      <img
                        src={coverUrl}
                        alt=""
                        className="yh-cover-img"
                        loading="lazy"
                        onError={() => markCoverFailed(project.id)}
                      />
                    ) : (
                      <div className="yh-cover-fallback">
                        <BookOpen size={24} strokeWidth={1.5} aria-hidden="true" />
                        <span>{failedCovers[project.id] ? 'Sampul gagal dimuat' : 'Tanpa sampul'}</span>
                      </div>
                    )}

                    <span className={`yh-status-badge is-${status.tone}`.trim()}>
                      <StatusIcon tone={status.tone} />
                      <span>{status.label}</span>
                    </span>

                    <span className="yh-cover-open-cta" aria-hidden="true">
                      <span>{project.isMissing ? 'Tautkan ulang' : 'Buka'}</span>
                      <ArrowUpRight size={15} strokeWidth={1.8} />
                    </span>
                  </div>

                  <div className="yh-card-body">
                    <h3 className="yh-card-title" title={project.seriesTitle}>
                      {project.seriesTitle}
                    </h3>

                    <div className="yh-card-meta">
                      {prog.pagesCount > 0 ? (
                        <span className="yh-mono">{prog.pagesCount} halaman</span>
                      ) : (
                        <span>—</span>
                      )}
                      {age && <span>{age}</span>}
                    </div>

                    {prog.hasProgress && prog.pagesCount > 0 && (
                      <div className="yh-card-progress">
                        <div className="yh-card-progress-bar" aria-hidden="true">
                          <div
                            className={`yh-card-progress-fill ${prog.isDone ? 'is-done' : ''}`.trim()}
                            style={{ width: `${prog.percent}%` }}
                          />
                        </div>
                        <span className="yh-card-progress-text">
                          {prog.completedPages}/{prog.pagesCount} halaman
                        </span>
                      </div>
                    )}
                  </div>
                </button>
              </article>
            );
          })}
        </div>
      ) : (
        <div className="yh-shelf-list" role="list">
          {visibleProjects.map(project => {
            const coverUrl = !failedCovers[project.id] ? resolveCoverUrl(project.coverImage) : null;
            const age = formatIndonesianAge(project.lastEdited, project.lastEditedTimestamp);
            const prog = getProjectProgressData(project);
            const status = getStatusInfo(project, prog.isDone, prog.percent);
            return (
              <div
                key={project.id}
                role="listitem"
                className={`yh-list-row ${project.isMissing ? 'is-missing' : ''}`.trim()}
                onContextMenu={event => handleCardContextMenu(event, project)}
              >
                <button
                  type="button"
                  className="yh-list-trigger"
                  aria-label={`Buka ${project.seriesTitle}, ${prog.pagesCount > 0 ? `${prog.pagesCount} halaman, ` : ''}${status.label}`}
                  onClick={() => handleCardActivate(project)}
                >
                  <span className="yh-list-thumb">
                    {coverUrl ? (
                      <img src={coverUrl} alt="" loading="lazy" onError={() => markCoverFailed(project.id)} />
                    ) : (
                      <BookOpen size={15} strokeWidth={1.5} aria-hidden="true" />
                    )}
                  </span>

                  <span className="yh-list-title" title={project.seriesTitle}>
                    {project.seriesTitle}
                  </span>

                  <span className="yh-list-prog-cell">
                    {prog.hasProgress && prog.pagesCount > 0 ? (
                      <>
                        <span className="yh-card-progress-bar" aria-hidden="true">
                          <span
                            className={`yh-card-progress-fill ${prog.isDone ? 'is-done' : ''}`.trim()}
                            style={{ display: 'block', width: `${prog.percent}%` }}
                          />
                        </span>
                        <span className="yh-card-progress-text">
                          {prog.completedPages}/{prog.pagesCount} halaman
                        </span>
                      </>
                    ) : prog.pagesCount > 0 ? (
                      <span className="yh-card-progress-text">{prog.pagesCount} halaman</span>
                    ) : null}
                  </span>

                  <span className={`yh-list-status-pill is-${status.tone}`.trim()}>
                    <StatusIcon tone={status.tone} />
                    <span>{status.label}</span>
                  </span>

                  <span className="yh-list-age">{age || 'Baru saja'}</span>
                </button>

                <ShelfActionMenu
                  project={project}
                  onOpen={() => handleCardActivate(project)}
                  onReveal={() => onRevealInFolder(project)}
                  onRequestRemove={() => setConfirmDeleteProject(project)}
                />
              </div>
            );
          })}
        </div>
      )}

      {/* Right-click context menu */}
      {contextMenu &&
        createPortal(
          <div
            ref={contextMenuRef}
            role="menu"
            aria-label={`Menu konteks ${contextMenu.project.seriesTitle}`}
            className="yh-menu-content"
            style={{ position: 'fixed', left: contextMenu.x, top: contextMenu.y }}
          >
            <button
              type="button"
              role="menuitem"
              className="yh-menu-item"
              onClick={() => {
                const target = contextMenu.project;
                setContextMenu(null);
                handleCardActivate(target);
              }}
            >
              <FolderOpen size={14} strokeWidth={1.65} aria-hidden="true" />
              <span>Buka</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="yh-menu-item"
              disabled={!contextMenu.project.folderPath}
              onClick={() => {
                const target = contextMenu.project;
                setContextMenu(null);
                onRevealInFolder(target);
              }}
            >
              <ExternalLink size={14} strokeWidth={1.65} aria-hidden="true" />
              <span>Tampilkan di folder</span>
            </button>
            <div className="yh-menu-sep" />
            <button
              type="button"
              role="menuitem"
              className="yh-menu-item is-danger"
              onClick={() => {
                const target = contextMenu.project;
                setContextMenu(null);
                setConfirmDeleteProject(target);
              }}
            >
              <Trash2 size={14} strokeWidth={1.65} aria-hidden="true" />
              <span>Hapus dari rak</span>
            </button>
          </div>,
          window.document.body,
        )}

      {/* Confirm delete from shelf */}
      <ConfirmDialog
        open={Boolean(confirmDeleteProject)}
        title="Hapus bab dari rak?"
        description={
          confirmDeleteProject
            ? `"${confirmDeleteProject.seriesTitle}" akan dihapus dari daftar Rak Studio. Berkas asli di komputer Anda tidak akan terhapus.`
            : ''
        }
        confirmLabel="Hapus dari rak"
        cancelLabel="Batal"
        confirmVariant="danger"
        onConfirm={() => {
          if (confirmDeleteProject) {
            onRemoveProject(confirmDeleteProject);
          }
          setConfirmDeleteProject(null);
        }}
        onCancel={() => setConfirmDeleteProject(null)}
      />

      {/* Missing / corrupted file relink dialog */}
      {missingPromptProject && (
        <div
          className="yh-dialog-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Cari ulang lokasi bab"
          onPointerDown={event => {
            if (event.target === event.currentTarget) setMissingPromptProject(null);
          }}
        >
          <div className="yh-dialog-box">
            <div className="yh-dialog-head">
              <div className="yh-dialog-title-row">
                <AlertTriangle size={18} strokeWidth={1.75} aria-hidden="true" />
                <h3 className="yh-dialog-title">Berkas tidak ditemukan atau rusak</h3>
              </div>
              <button
                type="button"
                className="yh-btn yh-btn-ghost yh-btn-icon"
                aria-label="Tutup dialog"
                onClick={() => setMissingPromptProject(null)}
              >
                <X size={16} strokeWidth={1.75} aria-hidden="true" />
              </button>
            </div>
            <p className="yh-dialog-desc">
              {missingPromptProject.folderPath ? (
                <>
                  Folder atau berkas untuk <strong>{missingPromptProject.seriesTitle}</strong> tidak ditemukan di lokasi terakhir atau tidak dapat dibaca.
                </>
              ) : (
                <>
                  Lokasi berkas untuk <strong>{missingPromptProject.seriesTitle}</strong> belum tersimpan pada riwayat lama. Tautkan ulang berkas gambar/.yui atau folder manganya.
                </>
              )}
            </p>
            {missingPromptProject.folderPath && (
              <div className="yh-dialog-path" title={missingPromptProject.folderPath}>
                {missingPromptProject.folderPath}
              </div>
            )}
            <div className="yh-dialog-foot">
              <button
                type="button"
                className="yh-btn yh-btn-ghost"
                onClick={() => {
                  const target = missingPromptProject;
                  setMissingPromptProject(null);
                  setConfirmDeleteProject(target);
                }}
              >
                Hapus dari rak
              </button>
              <div className="yh-dialog-foot-right">
                <button
                  type="button"
                  className="yh-btn yh-btn-ghost"
                  onClick={() => setMissingPromptProject(null)}
                >
                  Batal
                </button>
                {onRelocateFile && (
                  <button
                    type="button"
                    className="yh-btn yh-btn-secondary"
                    onClick={() => {
                      const target = missingPromptProject;
                      setMissingPromptProject(null);
                      onRelocateFile(target);
                    }}
                  >
                    <FileImage size={15} strokeWidth={1.65} aria-hidden="true" />
                    <span>Pilih Berkas</span>
                  </button>
                )}
                <button
                  type="button"
                  className="yh-btn yh-btn-primary"
                  onClick={() => {
                    const target = missingPromptProject;
                    setMissingPromptProject(null);
                    onRelocateProject(target);
                  }}
                >
                  <FolderOpen size={15} strokeWidth={1.65} aria-hidden="true" />
                  <span>Pilih Folder</span>
                </button>
              </div>
            </div>
          </div>
        </div>
      )}
    </section>
  );
};
