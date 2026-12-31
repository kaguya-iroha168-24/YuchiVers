import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from 'react';
import { createPortal } from 'react-dom';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  Circle,
  Loader2,
  Search,
  XCircle,
} from 'lucide-react';
import { toast as sonnerToast } from 'sonner';

/* ==========================================================================
   Toast (wraps already-mounted Sonner Toaster — zero extra libraries)
   ========================================================================== */

export const Toast = {
  success: (message: string, description?: string) => {
    sonnerToast.success(message, description ? { description } : undefined);
  },
  error: (message: string, description?: string) => {
    sonnerToast.error(message, description ? { description } : undefined);
  },
  info: (message: string, description?: string) => {
    sonnerToast.message(message, description ? { description } : undefined);
  },
};

/* ==========================================================================
   SettingsSection (Card + Title + Description + Optional Header Action)
   ========================================================================== */

export function SettingsSection({
  title,
  description,
  headerAction,
  children,
  className = '',
}: {
  title: string;
  description?: string;
  headerAction?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={`ys-card ${className}`.trim()}>
      <div className="ys-card-head">
        <div className="ys-card-head-copy">
          <h4 className="ys-card-title">{title}</h4>
          {description && <p className="ys-card-desc">{description}</p>}
        </div>
        {headerAction && <div className="ys-card-head-action">{headerAction}</div>}
      </div>
      <div className="ys-card-body">{children}</div>
    </section>
  );
}

/* ==========================================================================
   SettingRow (Label + 1-line description on left, Control on right)
   ========================================================================== */

export function SettingRow({
  label,
  htmlFor,
  description,
  stacked = false,
  children,
}: {
  label: string;
  htmlFor?: string;
  description?: string;
  stacked?: boolean;
  children: ReactNode;
}) {
  return (
    <div className={`ys-setting-row ${stacked ? 'is-stacked' : ''}`.trim()}>
      <div className="ys-setting-row-copy">
        {htmlFor ? (
          <label htmlFor={htmlFor} className="ys-setting-label">
            {label}
          </label>
        ) : (
          <span className="ys-setting-label">{label}</span>
        )}
        {description && <span className="ys-setting-desc">{description}</span>}
      </div>
      <div className="ys-setting-control">{children}</div>
    </div>
  );
}

/* ==========================================================================
   Button (primary / secondary / ghost / danger)
   ========================================================================== */

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger';

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  loading?: boolean;
  iconOnly?: boolean;
}

export function Button({
  variant = 'secondary',
  loading = false,
  iconOnly = false,
  disabled,
  className = '',
  type = 'button',
  children,
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      disabled={disabled || loading}
      className={`ys-btn ys-btn-${variant} ${iconOnly ? 'is-icon-only' : ''} ${className}`.trim()}
      {...rest}
    >
      {loading && <Loader2 size={14} strokeWidth={1.75} className="ys-spin" aria-hidden="true" />}
      {children}
    </button>
  );
}

/* ==========================================================================
   Switch (Accessible toggle — active red solid #E11D48, min 36px hit area)
   ========================================================================== */

export function Switch({
  checked,
  onChange,
  ariaLabel,
  id,
  disabled = false,
  firstControlSection,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  ariaLabel: string;
  id?: string;
  disabled?: boolean;
  firstControlSection?: string;
}) {
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      data-section-first-control={firstControlSection}
      className="ys-switch-hit"
      onClick={() => {
        if (!disabled) onChange(!checked);
      }}
    >
      <span className="ys-switch-track" aria-hidden="true">
        <span className="ys-switch-thumb" />
      </span>
    </button>
  );
}

/* ==========================================================================
   StatusBadge (Icon + Text — zero glow)
   ========================================================================== */

export type StatusBadgeTone = 'ok' | 'warn' | 'error' | 'neutral' | 'accent' | 'loading';

export function StatusBadge({
  tone = 'neutral',
  children,
  title,
  icon,
  mono = false,
}: {
  tone?: StatusBadgeTone;
  children: ReactNode;
  title?: string;
  icon?: ReactNode;
  mono?: boolean;
}) {
  const defaultIcon = (() => {
    if (icon !== undefined) return icon;
    switch (tone) {
      case 'ok':
        return <CheckCircle2 size={13} strokeWidth={1.8} aria-hidden="true" />;
      case 'warn':
        return <AlertTriangle size={13} strokeWidth={1.8} aria-hidden="true" />;
      case 'error':
        return <XCircle size={13} strokeWidth={1.8} aria-hidden="true" />;
      case 'loading':
        return <Loader2 size={13} strokeWidth={1.8} className="ys-spin" aria-hidden="true" />;
      default:
        return <Circle size={10} strokeWidth={2} aria-hidden="true" />;
    }
  })();

  return (
    <span className={`ys-badge is-${tone} ${mono ? 'ys-mono' : ''}`.trim()} title={title} role="status">
      {defaultIcon}
      <span>{children}</span>
    </span>
  );
}

/* ==========================================================================
   SegmentedControl (Arrow-key navigable radiogroup, zero blue active state)
   ========================================================================== */

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  disabled?: boolean;
}

export function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
  disabled = false,
  fullWidth = false,
  firstControlSection,
}: {
  options: ReadonlyArray<SegmentedOption<T>>;
  value: T;
  onChange: (next: T) => void;
  ariaLabel: string;
  disabled?: boolean;
  fullWidth?: boolean;
  firstControlSection?: string;
}) {
  const btnRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>, idx: number) => {
    const enabledIndices = options
      .map((opt, i) => (!disabled && !opt.disabled ? i : -1))
      .filter(i => i >= 0);
    if (enabledIndices.length <= 1) return;

    const currentPos = enabledIndices.indexOf(idx);
    let targetIndex: number | null = null;
    if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
      event.preventDefault();
      targetIndex = enabledIndices[(currentPos + 1) % enabledIndices.length];
    } else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
      event.preventDefault();
      targetIndex = enabledIndices[(currentPos - 1 + enabledIndices.length) % enabledIndices.length];
    } else if (event.key === 'Home') {
      event.preventDefault();
      targetIndex = enabledIndices[0];
    } else if (event.key === 'End') {
      event.preventDefault();
      targetIndex = enabledIndices[enabledIndices.length - 1];
    }

    if (targetIndex !== null) {
      const nextOpt = options[targetIndex];
      onChange(nextOpt.value);
      btnRefs.current[targetIndex]?.focus();
    }
  };

  return (
    <div
      className={`ys-segmented ${fullWidth ? 'is-full' : ''}`.trim()}
      role="radiogroup"
      aria-label={ariaLabel}
    >
      {options.map((opt, idx) => {
        const active = opt.value === value;
        const optDisabled = disabled || Boolean(opt.disabled);
        return (
          <button
            key={opt.value}
            ref={el => {
              btnRefs.current[idx] = el;
            }}
            type="button"
            role="radio"
            aria-checked={active}
            tabIndex={active ? 0 : -1}
            disabled={optDisabled}
            data-section-first-control={idx === 0 ? firstControlSection : undefined}
            className={`ys-seg-option ${active ? 'is-active' : ''}`.trim()}
            onClick={() => {
              if (!optDisabled) onChange(opt.value);
            }}
            onKeyDown={event => handleKeyDown(event, idx)}
          >
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}

/* ==========================================================================
   Portal Positioning Helper (shared by Select & MenuPopover)
   ========================================================================== */

function usePopoverCoords(
  open: boolean,
  anchorEl: HTMLElement | null,
  align: 'left' | 'right',
  minWidth?: number,
) {
  const [coords, setCoords] = useState<{
    left: number;
    width: number;
    top?: number;
    bottom?: number;
    maxHeight: number;
  } | null>(null);

  useEffect(() => {
    if (!open || !anchorEl) {
      setCoords(null);
      return;
    }
    const update = () => {
      if (!anchorEl || typeof anchorEl.getBoundingClientRect !== 'function') return;
      const rect = anchorEl.getBoundingClientRect();
      const vw = window.innerWidth || 1024;
      const vh = window.innerHeight || 768;
      const width = Math.min(Math.max(rect.width, minWidth ?? 0), vw - 24);
      const rawLeft = align === 'right' ? rect.right - width : rect.left;
      const left = Math.max(12, Math.min(rawLeft, vw - width - 12));
      const spaceBelow = vh - rect.bottom - 12;
      const spaceAbove = rect.top - 12;
      const openUp = spaceBelow < 210 && spaceAbove > spaceBelow;
      const maxHeight = Math.max(140, Math.min(296, openUp ? spaceAbove : spaceBelow));
      setCoords(
        openUp
          ? { left, width, bottom: vh - rect.top + 6, maxHeight }
          : { left, width, top: rect.bottom + 6, maxHeight },
      );
    };
    update();
    window.addEventListener('resize', update);
    window.addEventListener('scroll', update, true);
    return () => {
      window.removeEventListener('resize', update);
      window.removeEventListener('scroll', update, true);
    };
  }, [open, anchorEl, align, minWidth]);

  return coords;
}

/* ==========================================================================
   Select (Portal listbox, optional search, keyboard nav, Esc closes first)
   ========================================================================== */

export interface SelectOption<T extends string> {
  value: T;
  label: string;
  searchText?: string;
  disabled?: boolean;
  dividerBefore?: boolean;
}

export function Select<T extends string>({
  id,
  options,
  value,
  onChange,
  ariaLabel,
  placeholder = 'Pilih opsi',
  searchable = false,
  searchPlaceholder = 'Cari...',
  disabled = false,
  fullWidth = false,
  minPopoverWidth,
  renderValue,
  renderOption,
  firstControlSection,
  className = '',
}: {
  id?: string;
  options: ReadonlyArray<SelectOption<T>>;
  value: T;
  onChange: (next: T) => void;
  ariaLabel: string;
  placeholder?: string;
  searchable?: boolean;
  searchPlaceholder?: string;
  disabled?: boolean;
  fullWidth?: boolean;
  minPopoverWidth?: number;
  renderValue?: (option: SelectOption<T> | undefined) => ReactNode;
  renderOption?: (option: SelectOption<T>, selected: boolean) => ReactNode;
  firstControlSection?: string;
  className?: string;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [highlighted, setHighlighted] = useState(0);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const portalRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const listboxId = useId();

  const coords = usePopoverCoords(open, triggerRef.current, 'left', minPopoverWidth);

  const selectedOption = useMemo(
    () => options.find(opt => opt.value === value),
    [options, value],
  );

  const filteredOptions = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return options;
    return options.filter(opt => {
      const hay = `${opt.label} ${opt.searchText ?? ''} ${opt.value}`.toLowerCase();
      return hay.includes(q);
    });
  }, [options, query]);

  const closeAndReturnFocus = (restoreFocus: boolean) => {
    setOpen(false);
    setQuery('');
    if (restoreFocus) {
      requestAnimationFrame(() => triggerRef.current?.focus());
    }
  };

  useEffect(() => {
    if (!open) return;
    const selIdx = filteredOptions.findIndex(opt => opt.value === value);
    setHighlighted(selIdx >= 0 ? selIdx : 0);
  }, [open, value, filteredOptions.length]);

  useEffect(() => {
    if (!open) return;
    if (searchable) {
      requestAnimationFrame(() => searchRef.current?.focus());
    }
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (triggerRef.current?.contains(target) || portalRef.current?.contains(target)) return;
      closeAndReturnFocus(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        closeAndReturnFocus(true);
        return;
      }
      if (event.key === 'ArrowDown') {
        event.preventDefault();
        event.stopPropagation();
        setHighlighted(prev => (filteredOptions.length ? (prev + 1) % filteredOptions.length : 0));
      } else if (event.key === 'ArrowUp') {
        event.preventDefault();
        event.stopPropagation();
        setHighlighted(prev =>
          filteredOptions.length ? (prev - 1 + filteredOptions.length) % filteredOptions.length : 0,
        );
      } else if (event.key === 'Enter' && filteredOptions[highlighted] && !filteredOptions[highlighted].disabled) {
        event.preventDefault();
        event.stopPropagation();
        onChange(filteredOptions[highlighted].value);
        closeAndReturnFocus(true);
      }
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [open, searchable, filteredOptions, highlighted, onChange]);

  const portalStyle: CSSProperties = coords
    ? {
        left: coords.left,
        width: coords.width,
        maxHeight: coords.maxHeight,
        ...(coords.top !== undefined ? { top: coords.top } : { bottom: coords.bottom }),
      }
    : { visibility: 'hidden', left: 0, top: 0 };

  return (
    <>
      <button
        id={id}
        ref={triggerRef}
        type="button"
        disabled={disabled}
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listboxId : undefined}
        data-section-first-control={firstControlSection}
        className={`ys-select-trigger ${fullWidth ? 'is-full' : ''} ${className}`.trim()}
        onClick={() => {
          if (disabled) return;
          setQuery('');
          setOpen(prev => !prev);
        }}
        onKeyDown={event => {
          if (!open && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
            event.preventDefault();
            setOpen(true);
          }
        }}
      >
        <span className="ys-select-value">
          {renderValue ? renderValue(selectedOption) : (selectedOption?.label ?? placeholder)}
        </span>
        <ChevronDown
          size={15}
          strokeWidth={1.75}
          className={`ys-chevron ${open ? 'is-open' : ''}`.trim()}
          aria-hidden="true"
        />
      </button>

      {open &&
        createPortal(
          <div
            ref={portalRef}
            id={listboxId}
            role="listbox"
            aria-label={ariaLabel}
            data-atelier-select-open="true"
            className="ys-popover-portal"
            style={portalStyle}
          >
            {searchable && (
              <div className="ys-popover-search">
                <Search size={14} strokeWidth={1.65} aria-hidden="true" />
                <input
                  ref={searchRef}
                  type="text"
                  value={query}
                  onChange={event => {
                    setQuery(event.target.value);
                    setHighlighted(0);
                  }}
                  placeholder={searchPlaceholder}
                  aria-label={searchPlaceholder}
                />
              </div>
            )}
            <div className="ys-popover-list">
              {filteredOptions.length === 0 ? (
                <div className="ys-popover-empty">Tidak ada hasil cocok</div>
              ) : (
                filteredOptions.map((opt, idx) => {
                  const selected = opt.value === value;
                  const isHighlighted = idx === highlighted;
                  return (
                    <div key={opt.value}>
                      {opt.dividerBefore && <div className="ys-popover-divider" />}
                      <button
                        type="button"
                        role="option"
                        aria-selected={selected}
                        disabled={opt.disabled}
                        className={`ys-popover-option ${selected ? 'is-selected' : ''} ${isHighlighted ? 'is-highlighted' : ''}`.trim()}
                        onMouseEnter={() => setHighlighted(idx)}
                        onClick={() => {
                          if (opt.disabled) return;
                          onChange(opt.value);
                          closeAndReturnFocus(true);
                        }}
                      >
                        {renderOption ? renderOption(opt, selected) : <span>{opt.label}</span>}
                        {selected && <Check size={15} strokeWidth={1.9} className="ys-popover-check" aria-hidden="true" />}
                      </button>
                    </div>
                  );
                })
              )}
            </div>
          </div>,
          window.document.body,
        )}
    </>
  );
}

/* ==========================================================================
   MenuPopover (Portal action menu e.g. API key overflow ···, Esc closes first)
   ========================================================================== */

export function MenuPopover({
  open,
  anchorEl,
  onClose,
  ariaLabel,
  align = 'right',
  minWidth = 184,
  children,
}: {
  open: boolean;
  anchorEl: HTMLElement | null;
  onClose: (restoreFocus?: boolean) => void;
  ariaLabel: string;
  align?: 'left' | 'right';
  minWidth?: number;
  children: ReactNode;
}) {
  const menuRef = useRef<HTMLDivElement>(null);
  const coords = usePopoverCoords(open, anchorEl, align, minWidth);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (anchorEl?.contains(target) || menuRef.current?.contains(target)) return;
      onClose(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        onClose(true);
      }
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [open, anchorEl, onClose]);

  if (!open) return null;

  const style: CSSProperties = coords
    ? {
        left: coords.left,
        width: coords.width,
        maxHeight: coords.maxHeight,
        ...(coords.top !== undefined ? { top: coords.top } : { bottom: coords.bottom }),
      }
    : { visibility: 'hidden', left: 0, top: 0 };

  return createPortal(
    <div
      ref={menuRef}
      role="menu"
      aria-label={ariaLabel}
      data-atelier-select-open="true"
      className="ys-popover-portal"
      style={style}
    >
      {children}
    </div>,
    window.document.body,
  );
}

/* ==========================================================================
   ConfirmDialog (Portal sub-dialog with focus trap + Esc handling)
   ========================================================================== */

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel,
  cancelLabel = 'Batal',
  confirmVariant = 'danger',
  loading = false,
  onConfirm,
  onCancel,
}: {
  open: boolean;
  title: string;
  description: string;
  confirmLabel: string;
  cancelLabel?: string;
  confirmVariant?: 'primary' | 'danger';
  loading?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const dialogRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const descId = useId();

  useEffect(() => {
    if (!open) return;
    const prevActive = window.document.activeElement as HTMLElement | null;
    requestAnimationFrame(() => cancelRef.current?.focus());

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        if (!loading) onCancel();
        return;
      }
      if (event.key === 'Tab') {
        const items = [
          ...(dialogRef.current?.querySelectorAll<HTMLElement>('button:not(:disabled)') ?? []),
        ];
        const first = items[0];
        const last = items.at(-1);
        if (!first || !last) return;
        if (event.shiftKey && window.document.activeElement === first) {
          event.preventDefault();
          last.focus();
        } else if (!event.shiftKey && window.document.activeElement === last) {
          event.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      prevActive?.focus();
    };
  }, [open, loading, onCancel]);

  if (!open) return null;

  return createPortal(
    <div
      className="ys-confirm-backdrop"
      data-settings-subdialog-open="true"
      onPointerDown={event => {
        if (event.target === event.currentTarget && !loading) onCancel();
      }}
    >
      <div
        ref={dialogRef}
        className="ys-confirm-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={descId}
      >
        <div className="ys-confirm-head">
          <div className={`ys-confirm-icon ${confirmVariant === 'danger' ? 'is-danger' : ''}`.trim()} aria-hidden="true">
            <AlertTriangle size={18} strokeWidth={1.75} />
          </div>
          <div>
            <h3 id={titleId} className="ys-confirm-title">
              {title}
            </h3>
            <p id={descId} className="ys-confirm-desc">
              {description}
            </p>
          </div>
        </div>
        <div className="ys-confirm-actions">
          <button
            ref={cancelRef}
            type="button"
            className="ys-btn ys-btn-ghost"
            disabled={loading}
            onClick={onCancel}
          >
            {cancelLabel}
          </button>
          <Button variant={confirmVariant} loading={loading} onClick={onConfirm}>
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>,
    window.document.body,
  );
}
