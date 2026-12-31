import React, { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react';
import { toast } from 'sonner';
import {
  AlertTriangle,
  ArrowRight,
  BookOpen,
  Cpu,
  FolderOpen,
  FolderUp,
  Home,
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
import { loadAtelierSettings } from '../utils/settingsStorage';
import {
  loadRecentProjects,
  removeRecentProject,
  resolveCoverUrl,
  restoreRecentProject,
  updateProjectInfo,
  validateRecentProjects,
  type MangaProject,
} from '../utils/recentProjectsStorage';
import {
  formatIndonesianAge,
  getProjectProgressData,
  StudioShelf,
  type ShelfFilter,
  type ShelfSortMode,
  type ShelfViewMode,
} from './home/StudioShelf';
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
  if (!telemetry?.gpu || telemetry.gpu.vramTotalGb <= 0) return '';
  const used = telemetry.gpu.vramUsedGb.toFixed(1).replace('.', ',');
  const total = Number.isInteger(telemetry.gpu.vramTotalGb)
    ? String(telemetry.gpu.vramTotalGb)
    : telemetry.gpu.vramTotalGb.toFixed(1).replace('.', ',');
  return `${used}/${total} GB VRAM`;
}

function HomeTopBar({
  onOpenCommandPalette,
  onOpenProject,
  onOpenFolder,
  onOpenSettings,
}: {
  onOpenCommandPalette: () => void;
  onOpenProject: () => void;
  onOpenFolder: () => void;
  onOpenSettings: () => void;
}) {
  return (
    <header className="yh-topbar">
      <div className="yh-topbar-left">
        <MangaCleanLogo size={24} />
        <strong className="yh-brand-name">YuchiVers</strong>
      </div>

      <div className="yh-topbar-center">
        <button
          type="button"
          className="yh-search-trigger"
          onClick={onOpenCommandPalette}
          aria-label="Cari bab dan perintah (Ctrl K)"
        >
          <span className="yh-search-trigger-left">
            <Search size={15} strokeWidth={1.65} aria-hidden="true" />
            <span>Cari bab, perintah...</span>
          </span>
          <kbd className="yh-kbd">Ctrl K</kbd>
        </button>
      </div>

      <div className="yh-topbar-right">
        <button
          type="button"
          className="yh-btn yh-btn-primary"
          onClick={onOpenProject}
          aria-label="Buka manga (Ctrl O)"
        >
          <span>Buka manga</span>
          <kbd className="yh-kbd">Ctrl O</kbd>
        </button>

        <button
          type="button"
          className="yh-btn yh-btn-secondary"
          onClick={onOpenFolder}
          aria-label="Buka folder manga"
        >
          <FolderOpen size={15} strokeWidth={1.65} aria-hidden="true" />
          <span>Buka folder</span>
        </button>

        <button
          type="button"
          className="yh-btn yh-btn-ghost yh-btn-icon"
          onClick={onOpenSettings}
          aria-label="Pengaturan (Ctrl+,)"
          title="Pengaturan (Ctrl+,)"
        >
          <Settings size={17} strokeWidth={1.65} aria-hidden="true" />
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
  const navRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const homeActive = !activeSettingsSidebar && navSection === 'home';
  const chaptersActive = !activeSettingsSidebar && navSection === 'chapters';
  const fontsActive = activeSettingsSidebar === 'fonts';
  const modelsActive = activeSettingsSidebar === 'engine';

  const handleKeyNav = (event: ReactKeyboardEvent<HTMLButtonElement>, idx: number) => {
    const total = 4;
    let target: number | null = null;
    if (event.key === 'ArrowDown') target = (idx + 1) % total;
    else if (event.key === 'ArrowUp') target = (idx - 1 + total) % total;
    else if (event.key === 'Home') target = 0;
    else if (event.key === 'End') target = total - 1;
    if (target !== null) {
      event.preventDefault();
      navRefs.current[target]?.focus();
    }
  };

  return (
    <aside className="yh-sidebar" aria-label="Navigasi beranda">
      <nav className="yh-nav-section" aria-label="Navigasi utama">
        <button
          ref={el => {
            navRefs.current[0] = el;
          }}
          type="button"
          className={`yh-nav-item ${homeActive ? 'is-active' : ''}`.trim()}
          aria-current={homeActive ? 'page' : undefined}
          onClick={() => onSelectNav('home')}
          onKeyDown={event => handleKeyNav(event, 0)}
        >
          <span className="yh-nav-item-left">
            <span className="yh-nav-item-icon">
              <Home size={16} strokeWidth={1.65} aria-hidden="true" />
            </span>
            <span>Beranda</span>
          </span>
        </button>

        <button
          ref={el => {
            navRefs.current[1] = el;
          }}
          type="button"
          className={`yh-nav-item ${chaptersActive ? 'is-active' : ''}`.trim()}
          aria-current={chaptersActive ? 'page' : undefined}
          onClick={() => onSelectNav('chapters')}
          onKeyDown={event => handleKeyNav(event, 1)}
        >
          <span className="yh-nav-item-left">
            <span className="yh-nav-item-icon">
              <BookOpen size={16} strokeWidth={1.65} aria-hidden="true" />
            </span>
            <span>Semua bab</span>
          </span>
          <span className="yh-nav-count">{chaptersCount}</span>
        </button>
      </nav>

      <div className="yh-sidebar-sep" role="separator" />

      <nav className="yh-nav-section" aria-label="Alat">
        <span className="yh-nav-group-label">Alat</span>
        <button
          ref={el => {
            navRefs.current[2] = el;
          }}
          type="button"
          className={`yh-nav-item ${fontsActive ? 'is-active' : ''}`.trim()}
          aria-current={fontsActive ? 'page' : undefined}
          onClick={onOpenFonts}
          onKeyDown={event => handleKeyNav(event, 2)}
        >
          <span className="yh-nav-item-left">
            <span className="yh-nav-item-icon">
              <Type size={16} strokeWidth={1.65} aria-hidden="true" />
            </span>
            <span>Font komik</span>
          </span>
        </button>

        <button
          ref={el => {
            navRefs.current[3] = el;
          }}
          type="button"
          className={`yh-nav-item ${modelsActive ? 'is-active' : ''}`.trim()}
          aria-current={modelsActive ? 'page' : undefined}
          onClick={onOpenModels}
          onKeyDown={event => handleKeyNav(event, 3)}
        >
          <span className="yh-nav-item-left">
            <span className="yh-nav-item-icon">
              <Cpu size={16} strokeWidth={1.65} aria-hidden="true" />
            </span>
            <span>Model AI</span>
          </span>
        </button>
      </nav>
    </aside>
  );
}

function ContinueCard({
  title,
  coverUrl,
  lastPageLabel,
  completedPages,
  pagesCount,
  progressPercent,
  showProgress,
  ageLabel,
  onContinue,
}: {
  title: string;
  coverUrl: string | null;
  lastPageLabel: string | null;
  completedPages: number;
  pagesCount: number;
  progressPercent: number;
  showProgress: boolean;
  ageLabel: string | null;
  onContinue: () => void;
}) {
  const [imgFailed, setImgFailed] = useState(false);

  useEffect(() => {
    setImgFailed(false);
  }, [coverUrl]);

  const isDone = progressPercent >= 100 && pagesCount > 0;

  return (
    <section aria-label="Lanjutkan bab terakhir">
      <h2 className="yh-section-eyebrow">Lanjutkan</h2>
      <div className="yh-resume-card">
        <div className="yh-resume-cover">
          {coverUrl && !imgFailed ? (
            <img src={coverUrl} alt="" onError={() => setImgFailed(true)} />
          ) : (
            <BookOpen size={20} strokeWidth={1.5} aria-hidden="true" />
          )}
        </div>

        <div className="yh-resume-body">
          <div className="yh-resume-title-row">
            <h3 className="yh-resume-title" title={title}>
              {title}
            </h3>
          </div>

          {(lastPageLabel || ageLabel) && (
            <div className="yh-resume-meta">
              {lastPageLabel && <span className="yh-mono">{lastPageLabel}</span>}
              {ageLabel && <span>{ageLabel}</span>}
            </div>
          )}

          {showProgress && pagesCount > 0 && (
            <div className="yh-resume-progress-row">
              <div className="yh-progress-track" aria-hidden="true">
                <div
                  className={`yh-progress-fill ${isDone ? 'is-done' : ''}`.trim()}
                  style={{ width: `${Math.max(0, Math.min(100, progressPercent))}%` }}
                />
              </div>
              <span className="yh-progress-label">
                {completedPages}/{pagesCount} halaman
              </span>
            </div>
          )}
        </div>

        <button
          type="button"
          className="yh-btn yh-btn-primary yh-resume-cta"
          onClick={onContinue}
        >
          <span>Lanjutkan</span>
          <ArrowRight size={15} strokeWidth={1.8} aria-hidden="true" />
        </button>
      </div>
    </section>
  );
}

function DropStrip({
  onOpenProject,
}: {
  onOpenProject: () => void;
}) {
  return (
    <section
      role="button"
      tabIndex={0}
      aria-label="Seret folder, arsip, atau berkas komik untuk membuka"
      aria-describedby="yh-drop-formats"
      data-testid="home-dropzone"
      className="yh-dropstrip"
      onClick={onOpenProject}
      onKeyDown={event => {
        if (event.target !== event.currentTarget) return;
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          onOpenProject();
        }
      }}
    >
      <div className="yh-dropstrip-left">
        <div className="yh-dropstrip-icon" aria-hidden="true">
          <FolderUp size={18} strokeWidth={1.65} />
        </div>
        <span className="yh-dropstrip-text">
          Seret folder, arsip, atau proyek ke sini untuk membuka
        </span>
      </div>

      <div id="yh-drop-formats" className="yh-format-list">
        {FORMAT_LIST.map(fmt => (
          <span key={fmt} className="yh-format-chip">
            {fmt}
          </span>
        ))}
      </div>
    </section>
  );
}

function EmptyHomeDropzone({
  onOpenProject,
  onOpenFolder,
}: {
  onOpenProject: () => void;
  onOpenFolder: () => void;
}) {
  return (
    <section
      role="button"
      tabIndex={0}
      aria-label="Belum ada bab. Buka manga atau seret folder ke sini"
      aria-describedby="yh-empty-formats"
      data-testid="home-dropzone"
      className="yh-empty-hero"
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
      <div className="yh-empty-hero-icon" aria-hidden="true">
        <FolderUp size={26} strokeWidth={1.65} />
      </div>
      <h1 className="yh-empty-hero-title">Mulai bab manga pertama Anda</h1>
      <p className="yh-empty-hero-desc">
        Seret folder, arsip, atau proyek (.yui) ke mana saja di jendela ini, atau pilih langsung dari komputer Anda.
      </p>
      <div id="yh-empty-formats" className="yh-format-list">
        {FORMAT_LIST.map(fmt => (
          <span key={fmt} className="yh-format-chip">
            {fmt}
          </span>
        ))}
      </div>
      <div className="yh-empty-hero-actions">
        <button
          type="button"
          className="yh-btn yh-btn-primary"
          onClick={event => {
            event.stopPropagation();
            onOpenProject();
          }}
        >
          <span>Buka manga</span>
          <kbd className="yh-kbd">Ctrl O</kbd>
        </button>
        <button
          type="button"
          className="yh-btn yh-btn-secondary"
          onClick={event => {
            event.stopPropagation();
            onOpenFolder();
          }}
        >
          <FolderOpen size={15} strokeWidth={1.65} aria-hidden="true" />
          <span>Buka folder</span>
        </button>
      </div>
    </section>
  );
}

function HomeStatusBar({
  connected,
  telemetry,
  inpaintLabel,
  onReconnect,
}: {
  connected: boolean;
  telemetry: SystemTelemetry | null;
  inpaintLabel: string;
  onReconnect?: () => void;
}) {
  const gpuDetected = Boolean(
    telemetry?.gpu &&
      telemetry.gpu.mode &&
      !/cpu/i.test(telemetry.gpu.mode) &&
      (telemetry.gpu.vramTotalGb > 0 || /cuda|directml|gpu|rocm|metal/i.test(telemetry.gpu.mode)),
  );
  const gpuTitle = telemetry?.gpu?.shortName || telemetry?.gpu?.name || '';
  const vramCompact = formatVramCompact(telemetry);

  return (
    <footer className="yh-statusbar" aria-label="Status bar beranda">
      <div className="yh-status-left" aria-live="polite">
        {!connected ? (
          <span className="yh-status-item yh-status-offline">
            <WifiOff size={13} strokeWidth={1.75} aria-hidden="true" />
            <span>Engine offline</span>
            {onReconnect && (
              <button type="button" className="yh-retry-btn" onClick={onReconnect}>
                Coba lagi
              </button>
            )}
          </span>
        ) : gpuDetected ? (
          <>
            <span className="yh-status-item">
              <Cpu size={13} strokeWidth={1.75} className="yh-status-gpu-ok" aria-hidden="true" />
              <span className="yh-mono">{gpuTitle || 'GPU aktif'}</span>
            </span>
            <span className="yh-status-item yh-mono">{inpaintLabel}</span>
            {vramCompact && <span className="yh-status-item yh-mono">{vramCompact}</span>}
          </>
        ) : (
          <>
            <span className="yh-status-item yh-status-warn">
              <AlertTriangle size={13} strokeWidth={1.75} aria-hidden="true" />
              <span>GPU tidak tersedia (Mode CPU)</span>
            </span>
            <span className="yh-status-item yh-mono">{inpaintLabel}</span>
          </>
        )}
      </div>

      <div className="yh-status-right">
        {STATUS_SHORTCUTS.map(item => (
          <span key={item.keys} className="yh-shortcut-hint">
            <kbd className="yh-kbd">{item.keys}</kbd>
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
  const [validatingShelf, setValidatingShelf] = useState(false);
  const [isWindowDragOver, setIsWindowDragOver] = useState(false);
  const [navSection, setNavSection] = useState<HomeNavSection>('home');
  const [shelfFilter, setShelfFilter] = useState<ShelfFilter>('all');
  const [shelfSortMode, setShelfSortMode] = useState<ShelfSortMode>('recent');
  const [shelfViewMode, setShelfViewMode] = useState<ShelfViewMode>('grid');
  const [searchQuery, setSearchQuery] = useState('');
  const [telemetry, setTelemetry] = useState<SystemTelemetry | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const dragDepthRef = useRef(0);

  const inpaintLabel = useMemo(() => {
    const saved = loadAtelierSettings();
    return saved.inpainting?.defaultEngine === 'opencv' ? 'Solid / Telea' : 'LaMa ONNX';
  }, [activeSettingsSidebar]);

  useEffect(() => {
    setProjects(loadRecentProjects());
  }, [currentProject?.pageId, state?.chapter?.id, activeProjectId]);

  useEffect(() => {
    const saved = loadRecentProjects();
    if (!api || !saved.length) return;
    let cancelled = false;
    setValidatingShelf(true);
    void validateRecentProjects(saved, api, activeProjectId)
      .then(async validated => {
        if (cancelled) return;
        setProjects(validated);
        setValidatingShelf(false);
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
      })
      .catch(() => {
        if (!cancelled) setValidatingShelf(false);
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

  const handleWindowDragEnter = (event: React.DragEvent) => {
    event.preventDefault();
    event.stopPropagation();
    dragDepthRef.current += 1;
    if (!isWindowDragOver) setIsWindowDragOver(true);
  };

  const handleWindowDragOver = (event: React.DragEvent) => {
    event.preventDefault();
    event.stopPropagation();
    if (!isWindowDragOver) setIsWindowDragOver(true);
  };

  const handleWindowDragLeave = (event: React.DragEvent) => {
    event.preventDefault();
    event.stopPropagation();
    dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
    if (dragDepthRef.current === 0) {
      setIsWindowDragOver(false);
    }
  };

  const handleWindowDrop = async (event: React.DragEvent) => {
    event.preventDefault();
    event.stopPropagation();
    dragDepthRef.current = 0;
    setIsWindowDragOver(false);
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
  const latestResumableProject = useMemo(
    () => projects.find(p => !p.isMissing) ?? null,
    [projects],
  );

  const activeContinueInfo = useMemo(() => {
    if (hasActiveSession) {
      const pages = state?.chapter?.pages ?? [];
      const pageCount = Math.max(1, pages.length || (currentProject ? 1 : 0));
      const idx = pages.findIndex(p => p.id === state?.chapter?.activePageId);
      const pageIndex = idx >= 0 ? idx + 1 : 1;
      const donePages = pages.length
        ? pages.filter(p => p.cleaned || p.translated).length
        : currentProject && currentProject.dialogues.some(d => d.text.trim())
          ? 1
          : 0;
      const pct = Math.round((donePages / pageCount) * 100);
      const pageThumb = pages.find(p => p.id === state?.chapter?.activePageId)?.thumbnail;
      const coverUrl = activePageThumbnail || thumbDataUrl(pageThumb) || null;
      const title =
        currentProject?.projectName ||
        currentProject?.sourceName ||
        pages.find(p => p.id === state?.chapter?.activePageId)?.name ||
        'Sesi aktif';
      return {
        title,
        coverUrl,
        lastPageLabel: `Halaman ${pageIndex} dari ${pageCount}`,
        completedPages: donePages,
        pagesCount: pageCount,
        progressPercent: pct,
        showProgress: true,
        ageLabel: 'Sesi aktif',
        onContinue: onResumeSession,
      };
    }

    if (latestResumableProject) {
      const prog = getProjectProgressData(latestResumableProject);
      const lastPageLabel = latestResumableProject.lastActivePage
        ? `Halaman terakhir: ${latestResumableProject.lastActivePage}`
        : null;
      return {
        title: latestResumableProject.seriesTitle,
        coverUrl: resolveCoverUrl(latestResumableProject.coverImage),
        lastPageLabel,
        completedPages: prog.completedPages,
        pagesCount: prog.pagesCount,
        progressPercent: prog.percent,
        showProgress: prog.hasProgress && prog.pagesCount > 0,
        ageLabel: formatIndonesianAge(
          latestResumableProject.lastEdited,
          latestResumableProject.lastEditedTimestamp,
        ) || null,
        onContinue: () => onSelectProjectCard(latestResumableProject),
      };
    }

    return null;
  }, [
    hasActiveSession,
    state?.chapter,
    currentProject,
    activePageThumbnail,
    onResumeSession,
    latestResumableProject,
    onSelectProjectCard,
  ]);

  const isShelfEmpty = projects.length === 0 && !hasActiveSession;

  // Enter resumes last opened chapter when focus is not inside an interactive control or dialog
  useEffect(() => {
    if (navSection !== 'home' || !activeContinueInfo) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Enter' || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest('button, a, input, textarea, select, [role="button"], [role="dialog"], [role="alertdialog"], [role="menu"]')) {
        return;
      }
      if (window.document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"]')) return;
      event.preventDefault();
      activeContinueInfo.onContinue();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [navSection, activeContinueInfo]);

  return (
    <div
      className="yh-home-root"
      data-home-v4="true"
      onDragEnter={handleWindowDragEnter}
      onDragOver={handleWindowDragOver}
      onDragLeave={handleWindowDragLeave}
      onDrop={event => void handleWindowDrop(event)}
    >
      <HomeTopBar
        onOpenCommandPalette={() => (onOpenCommandPalette ? onOpenCommandPalette() : onOpenProject())}
        onOpenProject={onOpenProject}
        onOpenFolder={onOpenFolder}
        onOpenSettings={() => onOpenSettings('translation')}
      />

      <div className="yh-body">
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

        <main className="yh-main">
          <div className={`yh-container ${navSection === 'home' && isShelfEmpty ? 'is-empty-home' : ''}`.trim()}>
            {navSection === 'home' && !hasActiveSession && autosaveStatus?.available && onRestoreAutosave && (
              <section className="yh-autosave-banner" aria-label="Pemulihan sesi simpan otomatis">
                <div className="yh-autosave-copy">
                  <strong className="yh-autosave-title">
                    Sesi belum tersimpan ditemukan: {autosaveStatus.projectName || 'Proyek terakhir'}
                  </strong>
                  <span className="yh-autosave-desc">
                    {autosaveStatus.savedPagesCount ?? 1} halaman dari simpan otomatis siap dipulihkan.
                  </span>
                </div>
                <div className="yh-autosave-actions">
                  {onDismissAutosave && (
                    <button type="button" className="yh-btn yh-btn-ghost" onClick={onDismissAutosave}>
                      Abaikan
                    </button>
                  )}
                  <button type="button" className="yh-btn yh-btn-primary" onClick={onRestoreAutosave}>
                    Pulihkan sesi
                  </button>
                </div>
              </section>
            )}

            {navSection === 'home' && isShelfEmpty ? (
              <EmptyHomeDropzone onOpenProject={onOpenProject} onOpenFolder={onOpenFolder} />
            ) : (
              <>
                {navSection === 'home' && activeContinueInfo && (
                  <ContinueCard
                    title={activeContinueInfo.title}
                    coverUrl={activeContinueInfo.coverUrl}
                    lastPageLabel={activeContinueInfo.lastPageLabel}
                    completedPages={activeContinueInfo.completedPages}
                    pagesCount={activeContinueInfo.pagesCount}
                    progressPercent={activeContinueInfo.progressPercent}
                    showProgress={activeContinueInfo.showProgress}
                    ageLabel={activeContinueInfo.ageLabel}
                    onContinue={activeContinueInfo.onContinue}
                  />
                )}

                {navSection === 'home' && <DropStrip onOpenProject={onOpenProject} />}

                <StudioShelf
                  projects={projects}
                  activeProjectId={activeProjectId}
                  mode={navSection}
                  loading={validatingShelf}
                  filter={shelfFilter}
                  onFilterChange={setShelfFilter}
                  sortMode={shelfSortMode}
                  onSortModeChange={setShelfSortMode}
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
              </>
            )}
          </div>
        </main>
      </div>

      <HomeStatusBar
        connected={connected}
        telemetry={telemetry}
        inpaintLabel={inpaintLabel}
        onReconnect={onReconnect}
      />

      {isWindowDragOver && (
        <div className="yh-drag-overlay" role="status" aria-live="polite">
          <div className="yh-drag-overlay-box">
            <div className="yh-drag-overlay-icon" aria-hidden="true">
              <Upload size={26} strokeWidth={1.75} />
            </div>
            <h2 className="yh-drag-overlay-title">Lepas untuk membuka</h2>
            <p className="yh-drag-overlay-sub">
              Folder manga, gambar, arsip CBZ/PDF, atau proyek .yui
            </p>
            <div className="yh-format-list">
              {FORMAT_LIST.map(fmt => (
                <span key={fmt} className="yh-format-chip">
                  {fmt}
                </span>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
