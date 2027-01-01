import { useRef, type ReactNode } from 'react';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Download,
  FolderOpen,
  Home,
  MousePointer2,
  Package,
  Paintbrush,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  Redo2,
  Save,
  Search,
  Settings,
  Type,
  Undo2,
} from 'lucide-react';
import type { Bubble, DocumentState, Job } from '../api';
import type { ViewportController } from '../ui/viewport';
import { MangaCleanLogo } from './YuchiCleanIcons';
import { HfButton, HfKbd, HfSegmented } from './ui/HyperFlowControls';

export type WorkspaceStage = 'clean' | 'translate' | 'typeset' | 'qa';

export type StudioTool =
  | 'select'
  | 'pan'
  | 'manual'
  | 'text'
  | 'mask-add'
  | 'mask-erase'
  | 'heal-brush'
  | 'heal-touchup'
  | 'heal-pure'
  | 'heal-restore';
export type WorkflowStep = 1 | 2 | 3 | 4;
export type DockTab = 'Script' | 'Style' | 'Layers' | 'Healing' | 'Image';

export function FeatureBadge({ children = 'PLANNED' }: { children?: ReactNode }) {
  return <span className="feature-badge">{children}</span>;
}

export function ChromeButton({
  label,
  children,
  active,
  disabled,
  onClick,
}: {
  label: string;
  children: ReactNode;
  active?: boolean;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className={`chrome-button hf-icon-btn ${active ? 'active is-active' : ''}`}
      title={label}
      aria-label={label}
      aria-pressed={active}
      disabled={disabled}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

export function WorkflowStepper({ step, onStep }: { step: WorkflowStep; onStep: (step: WorkflowStep) => void }) {
  return (
    <nav className="workflow-stepper" aria-label="Workflow stepper">
      {(['Clean', 'Translate', 'Typeset', 'QA'] as const).map((label, index) => (
        <button
          key={label}
          aria-label={`${index + 1}. ${label}`}
          title={label}
          aria-current={step === index + 1 ? 'step' : undefined}
          onClick={() => onStep((index + 1) as WorkflowStep)}
        >
          <b>{index + 1}</b>
          <span>{label}</span>
        </button>
      ))}
    </nav>
  );
}

export function UndoRedoMenu({
  document,
  busy,
  onUndo,
  onRedo,
  onSave,
  onSaveYuiPack,
  pageCount,
  saveBusy,
}: {
  saveBusy?: boolean;
  document: DocumentState | null;
  busy: boolean;
  onUndo: () => void;
  onRedo: () => void;
  onSave: () => void;
  onSaveYuiPack?: () => void;
  pageCount?: number;
}) {
  const saveDisabled = !document || busy || saveBusy;
  const totalPages = Math.max(1, pageCount ?? 1);
  return (
    <div className="header-history" aria-label="Undo and Redo">
      <div className="hf-undo-group">
        <ChromeButton label="Undo (Ctrl+Z)" disabled={!document?.canUndo || busy} onClick={onUndo}>
          <Undo2 size={15} strokeWidth={1.65} />
        </ChromeButton>
        <ChromeButton label="Redo (Ctrl+Shift+Z)" disabled={!document?.canRedo || busy} onClick={onRedo}>
          <Redo2 size={15} strokeWidth={1.65} />
        </ChromeButton>
      </div>
      {onSaveYuiPack ? (
        <div className={`hf-save-split ${saveDisabled ? 'is-disabled' : ''}`}>
          <button
            type="button"
            className="hf-save-split-main"
            title="Simpan Perubahan (.yui · Ctrl+S)"
            aria-label="Save Project (Ctrl+S)"
            disabled={saveDisabled}
            onClick={onSave}
          >
            <Save size={15} strokeWidth={1.5} />
          </button>
          <DropdownMenu.Root>
            <DropdownMenu.Trigger asChild>
              <button
                type="button"
                className="hf-save-split-caret"
                title="Opsi Simpan (.yui / .yuipack)"
                aria-label="Opsi Simpan"
                disabled={saveDisabled}
              >
                <ChevronDown size={12} strokeWidth={1.75} />
              </button>
            </DropdownMenu.Trigger>
            <DropdownMenu.Portal>
              <DropdownMenu.Content
                className="hf-save-menu"
                align="end"
                sideOffset={6}
              >
                <DropdownMenu.Item className="hf-save-menu-item" onSelect={onSave}>
                  <Save size={14} strokeWidth={1.6} aria-hidden="true" />
                  <div className="hf-save-menu-copy">
                    <span className="hf-save-menu-title">Simpan Perubahan (.yui)</span>
                    <span className="hf-save-menu-sub">Halaman aktif &amp; yang berubah · Ctrl+S</span>
                  </div>
                </DropdownMenu.Item>
                <DropdownMenu.Item className="hf-save-menu-item is-pack" onSelect={onSaveYuiPack}>
                  <Package size={14} strokeWidth={1.6} aria-hidden="true" />
                  <div className="hf-save-menu-copy">
                    <span className="hf-save-menu-title">Simpan Semua (.yuipack)</span>
                    <span className="hf-save-menu-sub">
                      Kemas seluruh {totalPages} halaman jadi 1 file
                    </span>
                  </div>
                </DropdownMenu.Item>
              </DropdownMenu.Content>
            </DropdownMenu.Portal>
          </DropdownMenu.Root>
        </div>
      ) : (
        <ChromeButton label="Save Project (Ctrl+S)" disabled={saveDisabled} onClick={onSave}>
          <Save size={15} strokeWidth={1.5} />
        </ChromeButton>
      )}
    </div>
  );
}

const STAGE_OPTIONS: ReadonlyArray<{ value: WorkspaceStage; label: string; title: string }> = [
  { value: 'clean', label: 'Clean', title: 'Stage 01 · Clean & Inpaint' },
  { value: 'translate', label: 'Translate', title: 'Stage 02 · OCR & AI Translation' },
  { value: 'typeset', label: 'Typeset', title: 'Stage 03 · Live Typesetting & Style' },
  { value: 'qa', label: 'QA', title: 'Stage 04 · QA Lightbox & Export' },
];

export function StudioHeader(props: {
  processing?: boolean;
  scanBusy?: boolean;
  translateBusy?: boolean;
  tools?: ReactNode;
  document: DocumentState | null;
  busy: boolean;
  onOpen: () => void;
  onOpenFolder?: () => void;
  onSave: () => void;
  onSaveYuiPack?: () => void;
  onExport: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onSettings: () => void;
  onTranslate?: (scope: 'page' | 'chapter') => void;
  onProcess: () => void;
  onToggleAll: () => void;
  detectAll: boolean;
  pageCount: number;
  overlayMode: boolean;
  detectionMode: 'bubble' | 'text';
  onClean: () => void;
  canScan: boolean;
  canClean: boolean;
  cleanHint?: string;
  pages?: { number: number; previous?: () => void; next?: () => void };
  view?: ReactNode;
  leftCollapsed?: boolean;
  onToggleLeft?: () => void;
  rightCollapsed?: boolean;
  onToggleRight?: () => void;
  onHome?: () => void;
  isHome?: boolean;
  stage?: WorkspaceStage;
  onStageChange?: (stage: WorkspaceStage) => void;
  chapterTitle?: string;
  chapterChip?: { variant: 'ok' | 'warn' | 'err'; label: string; title?: string; onClick?: () => void } | null;
  onCommandPalette?: () => void;
}) {
  const file = props.document;
  const currentStage: WorkspaceStage = props.stage ?? 'typeset';
  const displayTitle = props.chapterTitle || file?.projectName || file?.sourceName || 'Yuchi';
  const pageNumLabel = props.pages ? String(props.pages.number).padStart(2, '0') : '00';
  const pageTotalLabel = String(Math.max(1, props.pageCount)).padStart(2, '0');

  return (
    <header className="studio-header hf-topbar">
      {/* Left: Home, Pages Toggle, Seal, Chapter Name, Page Stepper */}
      <div className="hf-topbar-left">
        {props.onHome && (
          <button
            type="button"
            onClick={props.onHome}
            className="hf-icon-btn"
            title="Home Hub"
            aria-label="Home"
          >
            <Home size={16} strokeWidth={1.5} />
          </button>
        )}
        {props.onToggleLeft && file && (
          <button
            type="button"
            onClick={props.onToggleLeft}
            className={`hf-pages-toggle-btn ${props.leftCollapsed ? 'is-collapsed' : ''}`}
            title={props.leftCollapsed ? 'Tampilkan panel Pages (Ctrl+B)' : 'Sembunyikan panel Pages (Ctrl+B)'}
            aria-label={props.leftCollapsed ? 'Tampilkan panel Pages' : 'Sembunyikan panel Pages'}
            aria-pressed={!props.leftCollapsed}
          >
            {props.leftCollapsed ? (
              <>
                <PanelLeftOpen size={15} strokeWidth={1.65} aria-hidden="true" />
                <span className="hf-pages-toggle-label">Pages</span>
              </>
            ) : (
              <PanelLeftClose size={15} strokeWidth={1.6} aria-hidden="true" />
            )}
          </button>
        )}
        <MangaCleanLogo size={24} />
        <span className="hf-chapter-title" title={displayTitle}>
          {displayTitle}
        </span>

        {props.pages && (
          <div className="hf-page-stepper" role="group" aria-label="Page navigation">
            <button
              type="button"
              aria-label="Previous page"
              disabled={!props.pages.previous}
              onClick={() => props.pages?.previous?.()}
            >
              <ChevronLeft size={14} strokeWidth={1.5} />
            </button>
            <output aria-label="Current page">
              {pageNumLabel} / {pageTotalLabel}
            </output>
            <button
              type="button"
              aria-label="Next page"
              disabled={!props.pages.next}
              onClick={() => props.pages?.next?.()}
            >
              <ChevronRight size={14} strokeWidth={1.5} />
            </button>
          </div>
        )}
      </div>

      {/* Center: 4-Stage Pipeline Switcher + 1P / All Scope Toggle */}
      <div className="hf-topbar-center">
        <HfSegmented<WorkspaceStage>
          value={currentStage}
          ariaLabel="Pipeline stage"
          accentUnderline
          className="hf-stage-switcher"
          options={STAGE_OPTIONS}
          onChange={next => props.onStageChange?.(next)}
        />
        {file && (
          <HfSegmented<'1p' | 'all'>
            value={props.detectAll && props.pageCount > 1 ? 'all' : '1p'}
            ariaLabel="Cakupan halaman (1 halaman atau semua)"
            compact
            className="hf-scope-switcher"
            disabled={props.busy || props.processing}
            options={[
              { value: '1p', label: '1P', title: 'Terapkan hanya pada 1 halaman aktif' },
              {
                value: 'all',
                label: 'All',
                title: props.pageCount > 1 ? `Terapkan pada semua ${props.pageCount} halaman` : 'Hanya 1 halaman tersedia',
                disabled: props.pageCount < 2,
              },
            ]}
            onChange={next => {
              if ((next === 'all') !== (props.detectAll && props.pageCount > 1)) {
                props.onToggleAll();
              }
            }}
          />
        )}
      </div>

      {/* Right: Undo/Redo, Save, Ctrl+K, Export, Settings */}
      <div className="hf-topbar-right">
        <UndoRedoMenu
          document={file}
          saveBusy={props.processing}
          busy={props.busy}
          onUndo={props.onUndo}
          onRedo={props.onRedo}
          onSave={props.onSave}
          onSaveYuiPack={props.onSaveYuiPack}
          pageCount={props.pageCount}
        />

        {props.onCommandPalette && (
          <button
            type="button"
            className="hf-cmd-trigger"
            onClick={props.onCommandPalette}
            aria-label="Command Palette (Ctrl+K)"
            title="Command Palette (Ctrl+K)"
          >
            <Search size={15} strokeWidth={1.5} aria-hidden="true" />
            <HfKbd>Ctrl+K</HfKbd>
          </button>
        )}

        <HfButton
          variant="secondary"
          className="hf-topbar-export"
          disabled={!file || props.busy || props.processing}
          onClick={props.onExport}
          title="Export Studio (Ctrl+E)"
          aria-label="Export"
        >
          <Download size={14} strokeWidth={1.5} aria-hidden="true" />
          <span className="hf-export-label">Export</span>
        </HfButton>

        <ChromeButton label="Settings (Ctrl+,)" onClick={props.onSettings}>
          <Settings size={16} strokeWidth={1.5} aria-hidden="true" />
        </ChromeButton>
      </div>
    </header>
  );
}

export function ToolRail({
  tool,
  onTool,
  ready,
  busy,
}: {
  tool: StudioTool;
  onTool: (tool: StudioTool) => void;
  ready: boolean;
  hasPreview?: boolean;
  busy: boolean;
  canPreview?: boolean;
  cleanHint?: string;
  onPreview?: () => void;
  onHealing?: () => void;
}) {
  const isHeal = tool === 'heal-brush' || tool === 'heal-pure' || tool === 'heal-restore' || tool.startsWith('mask-');
  return (
    <nav className="tool-rail top-tools segmented-tools" aria-label="Canvas tools">
      <ChromeButton
        label="Select / Edit Bubble (V)"
        active={tool === 'select'}
        disabled={!ready || busy}
        onClick={() => onTool('select')}
      >
        <MousePointer2 size={16} strokeWidth={1.5} />
      </ChromeButton>
      <ChromeButton
        label="Add Text Box (T)"
        active={tool === 'text'}
        disabled={!ready || busy}
        onClick={() => onTool('text')}
      >
        <Type size={16} strokeWidth={1.5} />
      </ChromeButton>
      <ChromeButton
        label="Spot Clean Brush (B)"
        active={isHeal}
        disabled={!ready || busy}
        onClick={() => onTool('heal-brush')}
      >
        <Paintbrush size={16} strokeWidth={1.5} />
      </ChromeButton>
    </nav>
  );
}

export function ContextToolbar(props: {
  children: ReactNode;
  leftCollapsed: boolean;
  rightCollapsed: boolean;
  onToggleLeft: () => void;
  onToggleRight: () => void;
}) {
  return (
    <details
      className="tool-overflow workspace-options"
      onKeyDown={event => {
        if (event.key === 'Escape') {
          event.currentTarget.open = false;
          event.currentTarget.querySelector('summary')?.focus();
        }
      }}
    >
      <summary aria-label="Workspace view and options" title="Workspace view and options">
        <PanelLeftClose size={16} strokeWidth={1.5} />
      </summary>
      <div>
        {props.children}
        <div className="context-dock-actions">
          <ChromeButton
            label={props.leftCollapsed ? 'Expand Page Strip' : 'Collapse Page Strip'}
            active={!props.leftCollapsed}
            onClick={props.onToggleLeft}
          >
            <PanelLeftClose size={16} strokeWidth={1.5} />
          </ChromeButton>
          <ChromeButton
            label={props.rightCollapsed ? 'Expand Inspector' : 'Collapse Inspector'}
            active={!props.rightCollapsed}
            onClick={props.onToggleRight}
          >
            <PanelRightClose size={16} strokeWidth={1.5} />
          </ChromeButton>
        </div>
      </div>
    </details>
  );
}

export function DockResizeHandle({
  side,
  width,
  minimum,
  maximum,
  onResize,
}: {
  side: 'left' | 'right';
  width: number;
  minimum: number;
  maximum: number;
  onResize: (width: number) => void;
}) {
  const start = useRef<{ x: number; width: number } | null>(null);
  const resize = (value: number) => onResize(Math.max(minimum, Math.min(maximum, Math.round(value))));
  return (
    <div
      className={`dock-resize-handle ${side}`}
      role="separator"
      aria-label={`Resize ${side} dock`}
      aria-orientation="vertical"
      aria-valuenow={width}
      aria-valuemin={minimum}
      aria-valuemax={maximum}
      tabIndex={0}
      onPointerDown={event => {
        event.currentTarget.setPointerCapture(event.pointerId);
        start.current = { x: event.clientX, width };
      }}
      onPointerMove={event => {
        if (start.current) resize(start.current.width + (event.clientX - start.current.x) * (side === 'left' ? 1 : -1));
      }}
      onPointerUp={event => {
        start.current = null;
        event.currentTarget.releasePointerCapture(event.pointerId);
      }}
      onPointerCancel={() => {
        start.current = null;
      }}
      onKeyDown={event => {
        if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
          event.preventDefault();
          resize(width + (event.key === 'ArrowRight' ? 8 : -8) * (side === 'left' ? 1 : -1));
        }
      }}
    />
  );
}

export function PageNavigator({
  document,
  originalUrl,
  onOpen,
}: {
  document: DocumentState | null;
  originalUrl: string | null;
  original?: HTMLImageElement | null;
  working?: HTMLImageElement | null;
  controller?: ViewportController;
  onCollapse?: () => void;
  onOpen: () => void;
}) {
  const total = document?.bubbles.filter(b => !b.excluded).length ?? 0;
  const done = document?.dialogues.filter(d => d.text.trim().length > 0).length ?? 0;
  const pct = total > 0 ? Math.min(100, Math.round((done / total) * 100)) : 0;
  const isDone = total > 0 && done >= total;

  return (
    <aside className="chapter-navigator hf-page-rail" aria-label="Page Strip">
      <div className="hf-rail-header">
        <span className="hf-rail-title">Pages</span>
        <div className="hf-rail-meta">
          <span className="hf-rail-counter">{document ? '1 / 1' : '0 / 0'}</span>
          <button
            type="button"
            className="hf-rail-add"
            onClick={onOpen}
            aria-label="Add pages"
            title="Add images"
          >
            +
          </button>
        </div>
      </div>
      <div className="hf-rail-list">
        {document ? (
          <div className={`hf-rail-item is-active ${isDone ? 'is-done' : ''}`}>
            <button type="button" className="hf-rail-item-btn" aria-current="page" onClick={() => {}}>
              <div className="hf-rail-thumb">
                {originalUrl && <img src={originalUrl} alt="Page 01 thumbnail" />}
              </div>
              <div className="hf-rail-info">
                <span className="hf-rail-name">Page 01</span>
                <div className="hf-rail-subrow">
                  <span>{total > 0 ? `${done}/${total}` : 'Raw'}</span>
                  {isDone && <Check size={12} strokeWidth={2} style={{ color: 'var(--status-ok)' }} />}
                </div>
                <div className="hf-rail-bar">
                  {pct > 0 && (
                    <div
                      className={`hf-rail-bar-fill ${isDone ? 'is-done' : ''}`}
                      style={{ width: `${pct}%` }}
                    />
                  )}
                </div>
              </div>
            </button>
          </div>
        ) : (
          <div className="dock-empty">
            No pages loaded.
            <HfButton variant="secondary" onClick={onOpen}>
              <FolderOpen size={14} strokeWidth={1.5} /> Open Image
            </HfButton>
          </div>
        )}
      </div>
    </aside>
  );
}

export function InspectorDock({
  children,
}: {
  cardTypography?: (bubble: Bubble) => ReactNode;
  document: DocumentState | null;
  selected: Set<string>;
  onSelect: (id: string, multi: boolean) => void;
  tab: DockTab;
  onTab: (tab: DockTab) => void;
  onCollapse: () => void;
  children: ReactNode;
  layerControls?: ReactNode;
  healingControls?: ReactNode;
  imageControls?: ReactNode;
  textControls?: ReactNode;
}) {
  return (
    <aside className="right-dock hf-inspector-inner" aria-label="Inspector">
      {children}
    </aside>
  );
}

export function EngineStatusBar({
  connected,
  document,
  job,
  activeContext,
  activeBubbleLabel,
  chapterChip,
  centerControls,
  rightControls,
  errorCount = 0,
  onJumpError,
  onCancel,
}: {
  activeContext?: string;
  activeBubbleLabel?: string | null;
  bubbleSummary?: string;
  chapterChip?: { variant: 'ok' | 'warn' | 'err'; label: string; title?: string; onClick?: () => void } | null;
  centerControls?: ReactNode;
  rightControls?: ReactNode;
  zoom?: ReactNode;
  zoomPercent?: number;
  errorCount?: number;
  onJumpError?: () => void;
  connected: boolean;
  document: DocumentState | null;
  job: Job | null;
  selected: number;
  tool: StudioTool;
  controller: ViewportController;
  onCancel?: () => void;
}) {
  const leftLabel =
    job?.status === 'running'
      ? job.message || 'Processing…'
      : activeContext || activeBubbleLabel || (document ? 'Ready' : connected ? 'Ready' : 'Disconnected');

  const chipToneClass =
    chapterChip?.variant === 'err' ? 'is-err' : chapterChip?.variant === 'ok' ? 'is-ok' : '';

  return (
    <footer className="engine-statusbar hf-statusbar yw-unified-statusbar" aria-label="Status bar">
      <div className="hf-status-left">
        {chapterChip && (
          chapterChip.onClick ? (
            <button
              type="button"
              className={`yw-status-chip-neutral yw-status-chip-btn ${chipToneClass}`.trim()}
              title={chapterChip.title}
              onClick={chapterChip.onClick}
            >
              {chapterChip.label}
            </button>
          ) : (
            <span className={`yw-status-chip-neutral ${chipToneClass}`.trim()} title={chapterChip.title}>
              {chapterChip.label}
            </span>
          )
        )}
        <span className="truncate">{leftLabel}</span>
        {document && !centerControls && (
          <span className="yw-status-dims">{document.width} × {document.height}</span>
        )}
        {job?.status === 'running' && onCancel && (
          <button
            type="button"
            onClick={onCancel}
            className="hf-overflow-jump"
            style={{ height: 20, minHeight: 20 }}
          >
            Cancel
          </button>
        )}
      </div>

      <div className="hf-status-center">
        {centerControls ?? (document ? `${document.width} × ${document.height}` : '')}
      </div>

      <div className="hf-status-right">
        {rightControls}
        {errorCount > 0 ? (
          <button
            type="button"
            className="hf-status-err-btn is-err"
            onClick={onJumpError}
            title="Jump to next overflow / error (Ctrl+Shift+N)"
          >
            <AlertTriangle size={12} strokeWidth={1.75} aria-hidden="true" />
            <span>{errorCount}</span>
          </button>
        ) : (
          <span className="hf-status-err-btn is-ok" title="0 errors">
            <Check size={12} strokeWidth={2} aria-hidden="true" />
            <span>0</span>
          </span>
        )}
      </div>
    </footer>
  );
}
