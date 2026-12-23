import React, { useMemo, useState, type RefObject } from 'react';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import {
  AlertTriangle,
  BookOpen,
  Check,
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
import { HfButton, HfSegmented } from '../ui/HyperFlowControls';

export type ShelfFilter = 'all' | 'progress' | 'done';
export type ShelfViewMode = 'grid' | 'list';

export interface StudioShelfProps {
  projects: MangaProject[];
  activeProjectId?: string | null;
  mode: 'home' | 'chapters';
  filter: ShelfFilter;
  onFilterChange: (next: ShelfFilter) => void;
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

function projectStageLabel(project: MangaProject): string {
  if (project.isMissing) return 'Lokasi hilang';
  const pct = Math.max(0, Math.min(100, project.progressPercent ?? 0));
  if (project.status === 'approved' || pct >= 100) return 'Selesai';
  if (pct > 0) return `Berjalan ${Math.round(pct)}%`;
  return 'Terdeteksi';
}

function ShelfActionMenu({
  project,
  onOpen,
  onReveal,
  onRemove,
}: {
  project: MangaProject;
  onOpen: () => void;
  onReveal: () => void;
  onRemove: () => void;
}) {
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <button
          type="button"
          className="hf-shelf-menu-btn"
          aria-label={`Menu aksi ${project.seriesTitle}`}
          onClick={event => event.stopPropagation()}
        >
          <MoreHorizontal size={15} strokeWidth={1.5} aria-hidden="true" />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          className="hf-home-dropdown"
          sideOffset={6}
          align="end"
          onClick={event => event.stopPropagation()}
        >
          <DropdownMenu.Item className="hf-home-dropdown-item" onSelect={onOpen}>
            <FolderOpen size={14} strokeWidth={1.5} aria-hidden="true" />
            <span>Buka</span>
          </DropdownMenu.Item>
          <DropdownMenu.Item
            className="hf-home-dropdown-item"
            disabled={!project.folderPath}
            onSelect={onReveal}
          >
            <ExternalLink size={14} strokeWidth={1.5} aria-hidden="true" />
            <span>Tampilkan di folder</span>
          </DropdownMenu.Item>
          <DropdownMenu.Separator className="hf-home-dropdown-sep" />
          <DropdownMenu.Item className="hf-home-dropdown-item is-danger" onSelect={onRemove}>
            <Trash2 size={14} strokeWidth={1.5} aria-hidden="true" />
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
  filter,
  onFilterChange,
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

  const visibleProjects = useMemo(() => {
    const q = mode === 'chapters' ? searchQuery.trim().toLowerCase() : '';
    const filtered = projects.filter(project => {
      const pct = Math.max(0, Math.min(100, project.progressPercent ?? 0));
      const isDone = project.status === 'approved' || pct >= 100;
      if (filter === 'done' && !isDone) return false;
      if (filter === 'progress' && isDone) return false;
      if (q) {
        const hay = `${project.seriesTitle} ${project.chapterTitle} ${project.folderPath}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
    return mode === 'chapters' ? filtered : filtered.slice(0, 8);
  }, [projects, mode, filter, searchQuery]);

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

  return (
    <section className="hf-home-shelf" aria-label={mode === 'chapters' ? 'Semua bab' : 'Rak studio'}>
      <div className="hf-shelf-head">
        <div className="hf-shelf-head-left">
          <h2 className="hf-shelf-title">{mode === 'chapters' ? 'Semua bab' : 'Rak studio'}</h2>
          <span className="hf-shelf-count" aria-label={`${visibleProjects.length} proyek`}>
            {visibleProjects.length}
          </span>
        </div>

        <div className="hf-shelf-head-right">
          {mode === 'chapters' && (
            <div className="hf-shelf-search">
              <Search size={13} strokeWidth={1.5} className="hf-shelf-search-icon" aria-hidden="true" />
              <input
                ref={searchInputRef}
                type="text"
                value={searchQuery}
                onChange={event => onSearchQueryChange(event.target.value)}
                placeholder="Cari bab..."
                aria-label="Cari di semua bab"
                className="hf-shelf-search-input"
              />
              {searchQuery && (
                <button
                  type="button"
                  className="hf-shelf-search-clear"
                  aria-label="Bersihkan pencarian"
                  onClick={() => onSearchQueryChange('')}
                >
                  <X size={12} strokeWidth={1.5} aria-hidden="true" />
                </button>
              )}
            </div>
          )}

          <HfSegmented<ShelfFilter>
            value={filter}
            ariaLabel="Filter rak studio"
            compact
            options={[
              { value: 'all', label: 'Semua' },
              { value: 'progress', label: 'Berjalan' },
              { value: 'done', label: 'Selesai' },
            ]}
            onChange={onFilterChange}
          />

          <div className="hf-shelf-view-toggle" role="group" aria-label="Mode tampilan rak">
            <button
              type="button"
              className={`hf-shelf-view-btn ${viewMode === 'grid' ? 'is-active' : ''}`}
              aria-label="Tampilan grid"
              aria-pressed={viewMode === 'grid'}
              onClick={() => onViewModeChange('grid')}
            >
              <LayoutGrid size={14} strokeWidth={1.5} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={`hf-shelf-view-btn ${viewMode === 'list' ? 'is-active' : ''}`}
              aria-label="Tampilan daftar"
              aria-pressed={viewMode === 'list'}
              onClick={() => onViewModeChange('list')}
            >
              <List size={14} strokeWidth={1.5} aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>

      {visibleProjects.length === 0 ? (
        <div className="hf-shelf-empty" role="status">
          <LayoutGrid size={20} strokeWidth={1.5} className="hf-shelf-empty-icon" aria-hidden="true" />
          <span className="hf-shelf-empty-text">
            {projects.length === 0
              ? 'Belum ada proyek. Buka manga pertama untuk mulai.'
              : 'Tidak ada bab yang cocok dengan filter saat ini.'}
          </span>
        </div>
      ) : viewMode === 'grid' ? (
        <div className="hf-shelf-grid">
          {visibleProjects.map((project, idx) => {
            const cover = resolveCoverUrl(project.coverImage);
            const age = formatIndonesianAge(project.lastEdited, project.lastEditedTimestamp);
            const pct = Math.max(0, Math.min(100, project.progressPercent ?? 0));
            const isDone = !project.isMissing && (project.status === 'approved' || pct >= 100);
            const animateStyle =
              idx < 8 ? ({ ['--shelf-stagger' as string]: `${idx * 20}ms` } as React.CSSProperties) : undefined;
            return (
              <article
                key={project.id}
                className={`hf-shelf-card ${idx < 8 ? 'is-animated' : ''} ${project.isMissing ? 'is-missing' : ''}`}
                style={animateStyle}
              >
                <div className="hf-shelf-card-top">
                  <button
                    type="button"
                    className="hf-shelf-card-trigger"
                    aria-label={`Buka ${project.seriesTitle}, ${project.pagesCount} halaman`}
                    onClick={() => handleCardActivate(project)}
                  >
                    <div className="hf-shelf-cover">
                      {cover ? (
                        <img src={cover} alt="" className="hf-shelf-cover-img" />
                      ) : (
                        <BookOpen size={18} strokeWidth={1.5} className="hf-shelf-cover-fallback" aria-hidden="true" />
                      )}

                      {project.isMissing ? (
                        <span className="hf-shelf-badge is-missing">
                          <AlertTriangle size={11} strokeWidth={1.5} aria-hidden="true" />
                          <span>Hilang</span>
                        </span>
                      ) : isDone ? (
                        <span className="hf-shelf-badge is-done">
                          <Check size={11} strokeWidth={1.75} aria-hidden="true" />
                          <span>Selesai</span>
                        </span>
                      ) : null}

                      <div className="hf-shelf-progress-track" aria-hidden="true">
                        {pct > 0 && (
                          <div
                            className={`hf-shelf-progress-fill ${isDone ? 'is-done' : ''}`}
                            style={{ width: `${pct}%` }}
                          />
                        )}
                      </div>
                    </div>

                    <div className="hf-shelf-card-body">
                      <span className="hf-shelf-card-title" title={project.seriesTitle}>
                        {project.seriesTitle}
                      </span>
                      <div className="hf-shelf-card-meta">
                        <span className="hf-shelf-meta-pages">{project.pagesCount} hal</span>
                        {age && <span className="hf-shelf-meta-age">{age}</span>}
                      </div>
                    </div>
                  </button>

                  <div className="hf-shelf-card-actions">
                    <ShelfActionMenu
                      project={project}
                      onOpen={() => handleCardActivate(project)}
                      onReveal={() => onRevealInFolder(project)}
                      onRemove={() => onRemoveProject(project)}
                    />
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      ) : (
        <div className="hf-shelf-list" role="list">
          {visibleProjects.map((project, idx) => {
            const cover = resolveCoverUrl(project.coverImage);
            const age = formatIndonesianAge(project.lastEdited, project.lastEditedTimestamp);
            const pct = Math.max(0, Math.min(100, project.progressPercent ?? 0));
            const isDone = !project.isMissing && (project.status === 'approved' || pct >= 100);
            const animateStyle =
              idx < 8 ? ({ ['--shelf-stagger' as string]: `${idx * 20}ms` } as React.CSSProperties) : undefined;
            return (
              <div
                key={project.id}
                role="listitem"
                className={`hf-shelf-row ${idx < 8 ? 'is-animated' : ''} ${project.isMissing ? 'is-missing' : ''}`}
                style={animateStyle}
              >
                <button
                  type="button"
                  className="hf-shelf-row-trigger"
                  aria-label={`Buka ${project.seriesTitle}, ${project.pagesCount} halaman`}
                  onClick={() => handleCardActivate(project)}
                >
                  <span className="hf-shelf-row-thumb">
                    {cover ? (
                      <img src={cover} alt="" className="hf-shelf-cover-img" />
                    ) : (
                      <BookOpen size={14} strokeWidth={1.5} className="hf-shelf-cover-fallback" aria-hidden="true" />
                    )}
                  </span>
                  <span className="hf-shelf-row-title" title={project.seriesTitle}>
                    {project.seriesTitle}
                  </span>
                  <span className="hf-shelf-row-stage">
                    {project.isMissing ? (
                      <span className="hf-shelf-inline-badge is-missing">
                        <AlertTriangle size={11} strokeWidth={1.5} aria-hidden="true" />
                        <span>Hilang</span>
                      </span>
                    ) : isDone ? (
                      <span className="hf-shelf-inline-badge is-done">
                        <Check size={11} strokeWidth={1.75} aria-hidden="true" />
                        <span>Selesai</span>
                      </span>
                    ) : (
                      <span className="hf-shelf-stage-text">{projectStageLabel(project)}</span>
                    )}
                  </span>
                  <span className="hf-shelf-row-pages">{project.pagesCount} hal</span>
                  <span className="hf-shelf-row-age">{age || 'Baru saja'}</span>
                </button>
                <ShelfActionMenu
                  project={project}
                  onOpen={() => handleCardActivate(project)}
                  onReveal={() => onRevealInFolder(project)}
                  onRemove={() => onRemoveProject(project)}
                />
              </div>
            );
          })}
        </div>
      )}

      {missingPromptProject && (
        <div
          className="hf-home-modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Cari ulang lokasi proyek"
          onPointerDown={event => {
            if (event.target === event.currentTarget) setMissingPromptProject(null);
          }}
        >
          <div className="hf-home-missing-dialog">
            <div className="hf-home-missing-head">
              <div className="hf-home-missing-title-row">
                <AlertTriangle size={16} strokeWidth={1.5} className="hf-home-icon-error" aria-hidden="true" />
                <h3>Cari ulang lokasi</h3>
              </div>
              <button
                type="button"
                className="hf-icon-btn"
                aria-label="Tutup dialog"
                onClick={() => setMissingPromptProject(null)}
              >
                <X size={15} strokeWidth={1.5} aria-hidden="true" />
              </button>
            </div>
            <p className="hf-home-missing-desc">
              {missingPromptProject.folderPath ? (
                <>
                  Folder atau berkas untuk <strong>{missingPromptProject.seriesTitle}</strong> tidak ditemukan di lokasi terakhir.
                </>
              ) : (
                <>
                  Lokasi berkas untuk <strong>{missingPromptProject.seriesTitle}</strong> belum tersimpan pada riwayat lama. Tautkan ulang berkas gambar/.yui atau folder manganya.
                </>
              )}
            </p>
            {missingPromptProject.folderPath && (
              <div className="hf-home-missing-path" title={missingPromptProject.folderPath}>
                {missingPromptProject.folderPath}
              </div>
            )}
            <div className="hf-home-missing-foot">
              <HfButton
                variant="ghost"
                onClick={() => {
                  const target = missingPromptProject;
                  setMissingPromptProject(null);
                  onRemoveProject(target);
                }}
              >
                Hapus dari rak
              </HfButton>
              <div className="hf-home-missing-actions">
                <HfButton variant="ghost" onClick={() => setMissingPromptProject(null)}>
                  Batal
                </HfButton>
                {onRelocateFile && (
                  <HfButton
                    variant="secondary"
                    onClick={() => {
                      const target = missingPromptProject;
                      setMissingPromptProject(null);
                      onRelocateFile(target);
                    }}
                  >
                    <FileImage size={14} strokeWidth={1.5} aria-hidden="true" />
                    <span>Pilih Berkas</span>
                  </HfButton>
                )}
                <HfButton
                  variant="secondary"
                  onClick={() => {
                    const target = missingPromptProject;
                    setMissingPromptProject(null);
                    onRelocateProject(target);
                  }}
                >
                  <FolderOpen size={14} strokeWidth={1.5} aria-hidden="true" />
                  <span>Pilih Folder</span>
                </HfButton>
              </div>
            </div>
          </div>
        </div>
      )}
    </section>
  );
};
