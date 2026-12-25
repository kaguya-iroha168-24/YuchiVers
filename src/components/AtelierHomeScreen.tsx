import React, { useEffect, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';
import {
  BookOpen,
  Cpu,
  FolderOpen,
  FolderUp,
  Home,
  ImagePlus,
  Search,
  Settings,
  Type,
  Upload,
  WifiOff,
} from 'lucide-react';
import {
  fetchSystemTelemetry,
  pickExportDirectory,
  pickOpenFiles,
  thumbDataUrl,
  type Api,
  type AutosaveStatus,
  type DocumentState,
  type State,
  type SystemTelemetry,
} from '../api';
import { MangaCleanLogo } from './YuchiCleanIcons';
import { extractDroppedFiles } from '../utils/fileDrop';
import {
  loadRecentProjects,
  removeRecentProject,
  restoreRecentProject,
  updateProjectInfo,
  validateRecentProjects,
  type MangaProject,
} from '../utils/recentProjectsStorage';
import { HfButton, HfKbd } from './ui/HyperFlowControls';
import { StudioShelf, type ShelfFilter, type ShelfViewMode } from './home/StudioShelf';
import type { SettingsSectionId } from './PreferencesDialog';

export type HomeSettingsTarget = SettingsSectionId;

export interface AtelierHomeScreenProps {
  currentProject: DocumentState | null;
  state: State;
  connected: boolean;
  api: Api | null;
  activeProjectId?: string | null;
  activePageThumbnail?: string | null;
  activeSettingsSidebar?: 'fonts' | 'engine' | null;
  onOpenProject: () => void;
  onOpenFolder: () => void;
  onNewProject: (details: {
    series: string;
    chapter: string;
    sourceLang: string;
    targetLang: string;
    preset: string;
    coverImage?: string;
    folderPath?: string;
    files?: File[];
  }) => void;
  onResumeSession: () => void;
  onReconnect?: () => void;
  onOpenQA?: () => void;
  onOpenExport?: () => void;
  onOpenCommandPalette?: () => void;
  onSelectProjectCard: (project: MangaProject) => void;
  onOpenSettings: (section: SettingsSectionId, fromSidebar?: 'fonts' | 'engine') => void;
  onDropFiles?: (files: File[]) => void;
  autosaveStatus?: AutosaveStatus | null;
  onRestoreAutosave?: () => void;
  onDismissAutosave?: () => void;
}

type HomeNavSection = 'home' | 'chapters';

const STATUS_SHORTCUTS = [
  { keys: 'Ctrl O', label: 'Buka' },
  { keys: 'Ctrl K', label: 'Perintah' },
  { keys: 'Ctrl ,', label: 'Pengaturan' },
] as const;

const FORMAT_LIST = ['PNG', 'JPG', 'WEBP', 'CBZ', 'PDF', '.yui'] as const;

function formatVramCompact(telemetry: SystemTelemetry | null): string {
  if (!telemetry?.gpu) return 'CPU';
  if (telemetry.gpu.vramTotalGb > 0) {
    const used = telemetry.gpu.vramUsedGb.toFixed(1).replace('.', ',');
    const total = Number.isInteger(telemetry.gpu.vramTotalGb)
      ? String(telemetry.gpu.vramTotalGb)
      : telemetry.gpu.vramTotalGb.toFixed(1).replace('.', ',');
    return `${used}/${total} GB`;
  }
  return telemetry.gpu.mode || 'CPU';
}

function HomeTopBar({
  onOpenCommandPalette,
  onOpenSettings,
}: {
  onOpenCommandPalette: () => void;
  onOpenSettings: () => void;
}) {
  return (
    <header className="hf-home-topbar">
      <div className="hf-home-topbar-left">
        <MangaCleanLogo size={22} />
        <strong className="hf-home-brand-name">YuchiVers</strong>
      </div>

      <div className="hf-home-topbar-center">
        <button
          type="button"
          className="hf-home-search-btn"
          onClick={onOpenCommandPalette}
          aria-label="Cari bab dan perintah (Ctrl K)"
        >
          <span className="hf-home-search-placeholder">
            <Search size={14} strokeWidth={1.5} aria-hidden="true" />
            <span>Cari bab, perintah…</span>
          </span>
          <HfKbd>Ctrl K</HfKbd>
        </button>
      </div>

      <div className="hf-home-topbar-right">
        <button
          type="button"
          className="hf-home-settings-btn"
          onClick={onOpenSettings}
          aria-label="Pengaturan (Ctrl+,)"
          title="Pengaturan (Ctrl+,)"
        >
          <Settings size={16} strokeWidth={1.5} aria-hidden="true" />
        </button>
      </div>
    </header>
  );
}

function HomeSidebar({
  navSection,
  activeSettingsSidebar,
  chaptersCount,
  onSelectNav,
  onOpenFonts,
  onOpenModels,
}: {
  navSection: HomeNavSection;
  activeSettingsSidebar?: 'fonts' | 'engine' | null;
  chaptersCount: number;
  onSelectNav: (next: HomeNavSection) => void;
  onOpenFonts: () => void;
  onOpenModels: () => void;
}) {
  const homeActive = !activeSettingsSidebar && navSection === 'home';
  const chaptersActive = !activeSettingsSidebar && navSection === 'chapters';
  const fontsActive = activeSettingsSidebar === 'fonts';
  const modelsActive = activeSettingsSidebar === 'engine';

  return (
    <aside className="hf-home-rail" aria-label="Navigasi studio">
      <nav className="hf-home-nav-group" aria-label="Utama">
        <button
          type="button"
          className={`hf-home-nav-item ${homeActive ? 'is-active' : ''}`}
          aria-current={homeActive ? 'page' : undefined}
          onClick={() => onSelectNav('home')}
        >
          <span className="hf-home-nav-label">
            <Home size={15} strokeWidth={1.5} aria-hidden="true" />
            <span>Beranda</span>
          </span>
        </button>

        <button
          type="button"
          className={`hf-home-nav-item ${chaptersActive ? 'is-active' : ''}`}
          aria-current={chaptersActive ? 'page' : undefined}
          onClick={() => onSelectNav('chapters')}
        >
          <span className="hf-home-nav-label">
            <BookOpen size={15} strokeWidth={1.5} aria-hidden="true" />
            <span>Semua bab</span>
          </span>
          <span className="hf-home-nav-count">{chaptersCount}</span>
        </button>
      </nav>

      <div className="hf-home-rail-divider" role="separator" />

      <nav className="hf-home-nav-group hf-home-nav-resources" aria-label="Sumber daya">
        <button
          type="button"
          className={`hf-home-nav-item is-resource ${fontsActive ? 'is-active' : ''}`}
          aria-current={fontsActive ? 'page' : undefined}
          onClick={onOpenFonts}
        >
          <span className="hf-home-nav-label">
            <Type size={15} strokeWidth={1.5} aria-hidden="true" />
            <span>Font komik</span>
          </span>
        </button>
        <button
          type="button"
          className={`hf-home-nav-item is-resource ${modelsActive ? 'is-active' : ''}`}
          aria-current={modelsActive ? 'page' : undefined}
          onClick={onOpenModels}
        >
          <span className="hf-home-nav-label">
            <Cpu size={15} strokeWidth={1.5} aria-hidden="true" />
            <span>Model AI</span>
          </span>
        </button>
      </nav>
    </aside>
  );
}

function ResumePanel({
  title,
  pageIndex,
  pageCount,
  previewUrl,
  stages,
  onResume,
}: {
  title: string;
  pageIndex: number;
  pageCount: number;
  previewUrl: string | null;
  stages: { cleanPct: number; translatePct: number; typesetPct: number };
  onResume: () => void;
}) {
  return (
    <section className="hf-home-resume" aria-label="Lanjutkan sesi aktif">
      <div className="hf-home-resume-thumb">
        {previewUrl ? (
          <img src={previewUrl} alt="" className="hf-home-resume-img" />
        ) : (
          <ImagePlus size={18} strokeWidth={1.5} className="hf-home-muted-icon" aria-hidden="true" />
        )}
      </div>

      <div className="hf-home-resume-info">
        <div className="hf-home-resume-top">
          <h1 className="hf-home-resume-title" title={title}>
            {title}
          </h1>
          <span className="hf-home-resume-page">
            Hal {pageIndex}/{pageCount}
          </span>
        </div>

        <div className="hf-home-stage-bars" aria-label="Progres tahap">
          {(
            [
              { label: 'Clean', pct: stages.cleanPct },
              { label: 'Translate', pct: stages.translatePct },
              { label: 'Typeset', pct: stages.typesetPct },
            ] as const
          ).map(item => (
            <div key={item.label} className="hf-home-stage-item">
              <span className="hf-home-stage-label">{item.label}</span>
              <div className="hf-home-stage-track" aria-hidden="true">
                <div
                  className={`hf-home-stage-fill ${item.pct >= 100 ? 'is-done' : ''}`}
                  style={{ width: `${Math.max(0, Math.min(100, item.pct))}%` }}
                />
              </div>
            </div>
          ))}
        </div>
      </div>

      <HfButton variant="secondary" shortcut="Enter" onClick={onResume} className="hf-home-resume-cta">
        <span>Lanjutkan</span>
      </HfButton>
    </section>
  );
}

function StartDropzone({
  isDragOver,
  onDragOver,
  onDragLeave,
  onDrop,
  onOpenProject,
  onOpenFolder,
}: {
  isDragOver: boolean;
  onDragOver: (event: React.DragEvent) => void;
  onDragLeave: (event: React.DragEvent<HTMLElement>) => void;
  onDrop: (event: React.DragEvent) => void;
  onOpenProject: () => void;
  onOpenFolder: () => void;
}) {
  return (
    <section
      role="button"
      tabIndex={0}
      aria-label="Mulai baru: buka manga atau seret folder ke sini"
      aria-describedby="hf-home-drop-formats"
      data-testid="home-dropzone"
      className={`hf-home-dropzone ${isDragOver ? 'is-dragover' : ''}`}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
      onClick={event => {
        if ((event.target as HTMLElement | null)?.closest('button')) return;
        onOpenProject();
      }}
      onKeyDown={event => {
        if (event.target !== event.currentTarget) return;
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          onOpenProject();
        }
      }}
    >
      <div className="hf-home-drop-left">
        <div className="hf-home-drop-icon" aria-hidden="true">
          {isDragOver ? <Upload size={20} strokeWidth={1.5} /> : <FolderUp size={20} strokeWidth={1.5} />}
        </div>
        <div className="hf-home-drop-copy">
          <span className="hf-home-drop-heading">
            {isDragOver ? 'Lepaskan untuk membuka' : 'Seret folder, arsip, atau proyek ke sini'}
          </span>
          <div id="hf-home-drop-formats" className="hf-home-drop-formats">
            {FORMAT_LIST.map(fmt => (
              <span key={fmt} className="hf-home-format-token">
                {fmt}
              </span>
            ))}
          </div>
        </div>
      </div>

      <div className="hf-home-drop-actions">
        <HfButton
          variant="primary"
          shortcut="Ctrl O"
          onClick={event => {
            event.stopPropagation();
            onOpenProject();
          }}
        >
          <span>Buka manga</span>
        </HfButton>
        <HfButton
          variant="secondary"
          onClick={event => {
            event.stopPropagation();
            onOpenFolder();
          }}
        >
          <FolderOpen size={14} strokeWidth={1.5} aria-hidden="true" />
          <span>Buka folder</span>
        </HfButton>
      </div>
    </section>
  );
}

function HomeStatusBar({
  connected,
  telemetry,
  onReconnect,
}: {
  connected: boolean;
  telemetry: SystemTelemetry | null;
  onReconnect?: () => void;
}) {
  const gpuTitle = telemetry?.gpu?.shortName || telemetry?.gpu?.name || 'CPU lokal';
  const vramCompact = formatVramCompact(telemetry);

  return (
    <footer className="hf-home-statusbar" aria-label="Status bar beranda">
      <div className="hf-home-status-left" aria-live="polite">
        {connected ? (
          <>
            <span className="hf-home-status-engine">
              <Cpu size={12} strokeWidth={1.5} className="hf-home-status-ok-icon" aria-hidden="true" />
              <span className="hf-home-status-mono">{gpuTitle}</span>
            </span>
            <span className="hf-home-status-mono">LaMa ONNX</span>
            <span className="hf-home-status-mono">{vramCompact}</span>
            <span className="hf-home-status-muted">Local-first</span>
          </>
        ) : (
          <span className="hf-home-status-offline">
            <WifiOff size={12} strokeWidth={1.5} aria-hidden="true" />
            <span>Engine offline</span>
            {onReconnect && (
              <button type="button" className="hf-home-retry-link" onClick={onReconnect}>
                Coba lagi
              </button>
            )}
          </span>
        )}
      </div>

      <div className="hf-home-status-right">
        {STATUS_SHORTCUTS.map(item => (
          <span key={item.keys} className="hf-home-shortcut-hint">
            <HfKbd>{item.keys}</HfKbd>
            <span>{item.label}</span>
          </span>
        ))}
      </div>
    </footer>
  );
}

export const AtelierHomeScreen: React.FC<AtelierHomeScreenProps> = ({
  currentProject,
  state,
  connected,
  api,
  activeProjectId,
  activePageThumbnail,
  activeSettingsSidebar,
  onOpenProject,
  onOpenFolder,
  onResumeSession,
  onReconnect,
  onOpenCommandPalette,
  onSelectProjectCard,
  onOpenSettings,
  onDropFiles,
  autosaveStatus,
  onRestoreAutosave,
  onDismissAutosave,
}) => {
  const [projects, setProjects] = useState<MangaProject[]>(() => loadRecentProjects());
  const [isDragOver, setIsDragOver] = useState(false);
  const [navSection, setNavSection] = useState<HomeNavSection>('home');
  const [shelfFilter, setShelfFilter] = useState<ShelfFilter>('all');
  const [shelfViewMode, setShelfViewMode] = useState<ShelfViewMode>('grid');
  const [searchQuery, setSearchQuery] = useState('');
  const [telemetry, setTelemetry] = useState<SystemTelemetry | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    setProjects(loadRecentProjects());
  }, [currentProject?.pageId, state?.chapter?.id, activeProjectId]);

  useEffect(() => {
    const saved = loadRecentProjects();
    if (!api || !saved.length) return;
    let cancelled = false;
    void validateRecentProjects(saved, api, activeProjectId).then(async validated => {
      if (cancelled) return;
      setProjects(validated);
      // Automatically detect parent Volume Cover (e.g. `Vol 4/Poster...jpg`) or upgrade legacy low-res PNG covers
      const needsRefresh = validated.filter(
        p =>
          !p.isMissing &&
          Boolean(p.folderPath || p.imagePaths?.[0]) &&
          (p.coverSource === undefined ||
            !p.coverImage ||
            p.coverImage.startsWith('data:image/png;base64,')),
      );
      for (const proj of needsRefresh) {
        if (cancelled) break;
        const target = proj.folderPath || proj.imagePaths?.[0];
        if (!target) continue;
        try {
          const fresh = await api.getCoverThumb(target);
          if (fresh.coverImage && !cancelled) {
            const nextList = updateProjectInfo(proj.id, {
              coverImage: fresh.coverImage,
              coverSource: fresh.isVolumeCover ? 'volume' : 'page',
            });
            setProjects(nextList);
          } else if (!cancelled) {
            const nextList = updateProjectInfo(proj.id, { coverSource: 'page' });
            setProjects(nextList);
          }
        } catch {
          // ignore cover refresh errors
        }
      }
    });
    return () => {
      cancelled = true;
    };
  }, [api, activeProjectId]);

  useEffect(() => {
    let cancelled = false;
    void fetchSystemTelemetry(api)
      .then(info => {
        if (!cancelled) setTelemetry(info);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [api, connected]);

  // '/' focuses local chapter search when in Semua bab view
  useEffect(() => {
    if (navSection !== 'chapters') return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest('input, textarea, select, [contenteditable="true"], [role="dialog"]')) return;
      event.preventDefault();
      searchInputRef.current?.focus();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [navSection]);

  const handleDragOver = (event: React.DragEvent) => {
    event.preventDefault();
    event.stopPropagation();
    if (!isDragOver) setIsDragOver(true);
  };

  const handleDragLeave = (event: React.DragEvent<HTMLElement>) => {
    event.preventDefault();
    event.stopPropagation();
    if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
    setIsDragOver(false);
  };

  const handleDrop = async (event: React.DragEvent) => {
    event.preventDefault();
    event.stopPropagation();
    setIsDragOver(false);
    const collected = await extractDroppedFiles(event.dataTransfer);
    if (collected.length > 0) {
      onDropFiles?.(collected);
    }
  };

  const handleRemoveProject = (project: MangaProject) => {
    setProjects(removeRecentProject(project.id));
    toast('Dihapus dari rak', {
      duration: 5000,
      action: {
        label: 'Urungkan',
        onClick: () => {
          setProjects(restoreRecentProject(project));
        },
      },
    });
  };

  const handleRevealInFolder = (project: MangaProject) => {
    if (!project.folderPath || !api) return;
    void api.revealPath(project.folderPath).catch(() => {});
  };

  const handleRelocateProject = async (project: MangaProject) => {
    const picked = await pickExportDirectory(project.folderPath || undefined, 'Pilih Folder Manga');
    if (picked) {
      const updatedList = updateProjectInfo(project.id, {
        folderPath: picked,
        imagePaths: undefined,
        isMissing: false,
      });
      setProjects(updatedList);
      const refreshed = updatedList.find(p => p.id === project.id);
      if (refreshed) onSelectProjectCard(refreshed);
    }
  };

  const handleRelocateFile = async (project: MangaProject) => {
    const picked = await pickOpenFiles({
      multiple: true,
      initialDir: project.folderPath || undefined,
      title: 'Pilih Berkas Manga atau Proyek (.yui)',
    });
    if (picked.length > 0) {
      const primary =
        picked.length === 1
          ? picked[0]
          : (picked[0].replace(/\\/g, '/').split('/').slice(0, -1).join('/') || picked[0]);
      const updatedList = updateProjectInfo(project.id, {
        folderPath: primary,
        imagePaths: picked.length > 1 ? picked : undefined,
        isMissing: false,
      });
      setProjects(updatedList);
      const refreshed = updatedList.find(p => p.id === project.id);
      if (refreshed) onSelectProjectCard(refreshed);
    }
  };

  const hasActiveSession = Boolean(currentProject || state?.chapter);
  const activePageCount = state?.chapter?.pages?.length || 1;
  const activePageIndex = useMemo(() => {
    if (!state?.chapter?.pages?.length) return 1;
    const idx = state.chapter.pages.findIndex(p => p.id === state.chapter?.activePageId);
    return idx >= 0 ? idx + 1 : 1;
  }, [state?.chapter]);

  const activeStageSummary = useMemo(() => {
    const pages = state?.chapter?.pages ?? [];
    const total = Math.max(1, pages.length || (currentProject ? 1 : 0));
    const cleaned = pages.length
      ? pages.filter(p => p.cleaned || p.bubbles > 0).length
      : currentProject && currentProject.bubbles.length > 0
        ? 1
        : 0;
    const translated = pages.length
      ? pages.filter(p => p.translated).length
      : currentProject && currentProject.dialogues.some(d => d.text.trim())
        ? 1
        : 0;
    const typesetRatio =
      currentProject && currentProject.bubbles.length > 0
        ? Math.min(1, currentProject.dialogues.filter(d => d.text.trim()).length / currentProject.bubbles.length)
        : translated / total;
    return {
      cleanPct: Math.round((cleaned / total) * 100),
      translatePct: Math.round((translated / total) * 100),
      typesetPct: Math.round(typesetRatio * 100),
    };
  }, [state?.chapter, currentProject]);

  const activePreviewUrl = useMemo(() => {
    if (activePageThumbnail) return activePageThumbnail;
    const pageThumb = state?.chapter?.pages.find(p => p.id === state.chapter?.activePageId)?.thumbnail;
    return thumbDataUrl(pageThumb);
  }, [activePageThumbnail, state?.chapter]);

  const resumeTitle =
    currentProject?.projectName ||
    currentProject?.sourceName ||
    state?.chapter?.pages.find(p => p.id === state.chapter?.activePageId)?.name ||
    'Sesi aktif';

  return (
    <div className="hf-home-root" data-home-v3="true">
      <HomeTopBar
        onOpenCommandPalette={() => (onOpenCommandPalette ? onOpenCommandPalette() : onOpenProject())}
        onOpenSettings={() => onOpenSettings('translation')}
      />

      <div className="hf-home-body">
        <HomeSidebar
          navSection={navSection}
          activeSettingsSidebar={activeSettingsSidebar}
          chaptersCount={projects.length}
          onSelectNav={next => {
            setNavSection(next);
            if (next === 'home') setSearchQuery('');
          }}
          onOpenFonts={() => onOpenSettings('fonts', 'fonts')}
          onOpenModels={() => onOpenSettings('engine', 'engine')}
        />

        <main className="hf-home-main">
          <div className="hf-home-container">
            {navSection === 'home' && !hasActiveSession && autosaveStatus?.available && onRestoreAutosave && (
              <section
                aria-label="Pemulihan sesi autosave"
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  gap: 12,
                  padding: '12px 16px',
                  borderRadius: 12,
                  background: 'rgba(245, 158, 11, 0.10)',
                  border: '1px solid rgba(245, 158, 11, 0.35)',
                  marginBottom: 14,
                }}
              >
                <div style={{ display: 'flex', flexDirection: 'column', gap: 2, minWidth: 0 }}>
                  <strong style={{ fontSize: 13, color: 'var(--text-primary)' }}>
                    Sesi belum tersimpan ditemukan: {autosaveStatus.projectName || 'Proyek terakhir'}
                  </strong>
                  <span style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                    {autosaveStatus.savedPagesCount ?? 1} halaman dari autosave siap dipulihkan.
                  </span>
                </div>
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, flex: 'none' }}>
                  {onDismissAutosave && (
                    <HfButton variant="ghost" onClick={onDismissAutosave}>
                      <span>Abaikan</span>
                    </HfButton>
                  )}
                  <HfButton variant="primary" onClick={onRestoreAutosave}>
                    <span>Pulihkan sesi</span>
                  </HfButton>
                </div>
              </section>
            )}

            {navSection === 'home' && hasActiveSession && (
              <ResumePanel
                title={resumeTitle}
                pageIndex={activePageIndex}
                pageCount={activePageCount}
                previewUrl={activePreviewUrl}
                stages={activeStageSummary}
                onResume={onResumeSession}
              />
            )}

            {navSection === 'home' && (
              <StartDropzone
                isDragOver={isDragOver}
                onDragOver={handleDragOver}
                onDragLeave={handleDragLeave}
                onDrop={handleDrop}
                onOpenProject={onOpenProject}
                onOpenFolder={onOpenFolder}
              />
            )}

            <StudioShelf
              projects={projects}
              activeProjectId={activeProjectId}
              mode={navSection}
              filter={shelfFilter}
              onFilterChange={setShelfFilter}
              viewMode={shelfViewMode}
              onViewModeChange={setShelfViewMode}
              searchQuery={searchQuery}
              onSearchQueryChange={setSearchQuery}
              searchInputRef={searchInputRef}
              onOpenProject={onSelectProjectCard}
              onRevealInFolder={handleRevealInFolder}
              onRelocateProject={project => void handleRelocateProject(project)}
              onRelocateFile={project => void handleRelocateFile(project)}
              onRemoveProject={handleRemoveProject}
            />
          </div>
        </main>
      </div>

      <HomeStatusBar connected={connected} telemetry={telemetry} onReconnect={onReconnect} />
    </div>
  );
};
