import { useState } from 'react';
import { AlertTriangle, BookMarked, Check, ChevronRight, FileText, Languages, Settings2, SlidersHorizontal } from 'lucide-react';
import type { DocumentState } from '../api';
import { sourceValue } from '../ui/sourceText';
import { HfButton, HfDisclosureCard, HfSegmented, HfToggle } from './ui/HyperFlowControls';

export function TranslateInspector({
  document,
  detectAll,
  pageCount,
  onToggleAll,
  activeBubbleId,
  activeTextId,
  overflowIds,
  approvedIds,
  translateBusy,
  disabled,
  includeFreeText,
  onIncludeFreeText,
  onlyEmptyOrChanged,
  onOnlyEmptyOrChanged,
  onTranslate,
  onSelectBubble,
  onSelectTextRegion,
  onOpenSettings,
  onOpenGlossary,
  onOpenManualBridge,
}: {
  document: DocumentState;
  detectAll: boolean;
  pageCount: number;
  onToggleAll?: () => void;
  activeBubbleId: string | null;
  activeTextId: string | null;
  overflowIds: Set<string>;
  approvedIds: Set<string>;
  translateBusy: boolean;
  disabled: boolean;
  includeFreeText: boolean;
  onIncludeFreeText: (next: boolean) => void;
  onlyEmptyOrChanged: boolean;
  onOnlyEmptyOrChanged: (next: boolean) => void;
  onTranslate: (scope: 'page' | 'chapter') => void;
  onSelectBubble: (id: string) => void;
  onSelectTextRegion: (id: string) => void;
  onOpenSettings: () => void;
  onOpenGlossary?: () => void;
  onOpenManualBridge?: () => void;
}) {
  const [settingsOpen, setSettingsOpen] = useState(false);
  const allPages = detectAll && pageCount > 1;
  const scope: 'page' | 'chapter' = allPages ? 'chapter' : 'page';

  const items = document.bubbles.filter(b => !b.excluded).length > 0
    ? document.bubbles
        .filter(b => !b.excluded)
        .map((bubble, idx) => {
          const region = document.textRegions.find(r => r.bubbleId === bubble.id);
          const dialogue = document.dialogues.find(d => d.bubble_id === bubble.id || (region && d.source_region_id === region.id));
          const hasErr = overflowIds.has(bubble.id) || (dialogue ? overflowIds.has(dialogue.id) : false);
          const isApproved = approvedIds.has(bubble.id) || (dialogue ? approvedIds.has(dialogue.id) : false);
          return {
            key: bubble.id,
            kind: 'bubble' as const,
            num: idx + 1,
            source: region ? sourceValue(region) : '',
            translation: dialogue?.text ?? '',
            ocrConfidence: region?.ocr?.confidence ?? null,
            ocrStatus: region?.ocr?.status ?? null,
            active: activeBubbleId === bubble.id,
            hasErr,
            isApproved,
          };
        })
    : document.textRegions.map((region, idx) => {
        const dialogue = document.dialogues.find(d => d.source_region_id === region.id);
        const hasErr = overflowIds.has(region.id) || (dialogue ? overflowIds.has(dialogue.id) : false);
        const isApproved = approvedIds.has(region.id) || (dialogue ? approvedIds.has(dialogue.id) : false);
        return {
          key: region.id,
          kind: 'region' as const,
          num: idx + 1,
          source: sourceValue(region),
          translation: dialogue?.text ?? '',
          ocrConfidence: region.ocr?.confidence ?? null,
          ocrStatus: region.ocr?.status ?? null,
          active: activeTextId === region.id,
          hasErr,
          isApproved,
        };
      });

  return (
    <>
      <div className="hf-inspector-head">
        <h2 className="hf-inspector-title">Translate</h2>
        <span style={{ fontFamily: 'var(--font-mono)', fontSize: 11, color: 'var(--text-muted)' }}>
          {items.length} regions
        </span>
      </div>

      {/* Scope + Primary Vermilion CTA */}
      <div className="hf-inspector-section">
        {onToggleAll && (
          <HfSegmented<'1p' | 'all'>
            value={allPages ? 'all' : '1p'}
            ariaLabel="Cakupan terjemahan"
            compact
            disabled={disabled || translateBusy}
            options={[
              { value: '1p', label: '1 Halaman', title: 'Terjemahkan halaman aktif saja' },
              {
                value: 'all',
                label: `Semua (${pageCount})`,
                title: 'Terjemahkan seluruh chapter',
                disabled: pageCount < 2,
              },
            ]}
            onChange={next => {
              if ((next === 'all') !== allPages) onToggleAll();
            }}
          />
        )}
        <HfButton
          variant="primary"
          disabled={disabled || translateBusy}
          shortcut="Ctrl+Shift+T"
          onClick={() => onTranslate(scope)}
          style={{ width: '100%' }}
        >
          <Languages size={15} strokeWidth={1.75} aria-hidden="true" />
          <span>
            {translateBusy
              ? 'Translating…'
              : allPages
                ? 'Translate Chapter'
                : 'Translate Page'}
          </span>
        </HfButton>
      </div>

      <div className="hf-inspector-divider" />

      {/* Script Queue List */}
      <div className="hf-inspector-scroll" role="list" aria-label="Detected dialogue queue">
        {items.length === 0 ? (
          <div
            style={{
              padding: '20px 12px',
              borderRadius: 'var(--radius-card)',
              background: 'var(--bg-canvas)',
              border: '1px solid var(--border-subtle)',
              fontSize: 12,
              lineHeight: '18px',
              color: 'var(--text-secondary)',
              textAlign: 'center',
            }}
          >
            No text boxes detected on this page yet. Press <strong>D</strong> in Clean stage to detect bubbles.
          </div>
        ) : (
          items.map(item => (
            <button
              key={item.key}
              type="button"
              role="listitem"
              onClick={() => (item.kind === 'bubble' ? onSelectBubble(item.key) : onSelectTextRegion(item.key))}
              style={{
                display: 'flex',
                alignItems: 'flex-start',
                gap: 8,
                width: '100%',
                padding: '8px 10px',
                borderRadius: 'var(--radius-control)',
                background: item.active ? 'var(--bg-control)' : 'var(--bg-canvas)',
                border: item.active ? '1px solid var(--border-strong)' : '1px solid var(--border-subtle)',
                textAlign: 'left',
                cursor: 'pointer',
              }}
            >
              <span
                style={{
                  fontFamily: 'var(--font-mono)',
                  fontSize: 11,
                  fontWeight: 600,
                  color: item.active ? 'var(--text-primary)' : 'var(--text-secondary)',
                  flex: 'none',
                  paddingTop: 1,
                }}
              >
                #{String(item.num).padStart(2, '0')}
              </span>
              <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 2 }}>
                <span
                  style={{
                    fontSize: 12,
                    fontWeight: 500,
                    color: item.translation ? 'var(--text-primary)' : 'var(--text-secondary)',
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    whiteSpace: 'nowrap',
                  }}
                >
                  {item.translation || item.source || 'Empty bubble'}
                </span>
                {item.translation && item.source && (
                  <span
                    style={{
                      fontSize: 11,
                      color: 'var(--text-muted)',
                      overflow: 'hidden',
                      textOverflow: 'ellipsis',
                      whiteSpace: 'nowrap',
                    }}
                  >
                    {item.source}
                  </span>
                )}
                {item.ocrConfidence !== null && item.ocrConfidence < 0.85 && (
                  <span
                    title={
                      item.ocrConfidence < 0.65
                        ? 'Keyakinan OCR rendah — periksa teks sumber sebelum menerjemahkan'
                        : 'Keyakinan OCR sedang'
                    }
                    style={{
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: 4,
                      alignSelf: 'flex-start',
                      fontFamily: 'var(--font-mono)',
                      fontSize: 10,
                      lineHeight: '14px',
                      padding: '1px 5px',
                      borderRadius: 4,
                      background:
                        item.ocrConfidence < 0.65
                          ? 'rgba(245, 158, 11, 0.16)'
                          : 'rgba(148, 163, 184, 0.14)',
                      color:
                        item.ocrConfidence < 0.65
                          ? 'var(--status-warn)'
                          : 'var(--text-muted)',
                    }}
                  >
                    OCR {Math.round(item.ocrConfidence * 100)}%
                    {item.ocrConfidence < 0.65 ? ' · Cek' : ''}
                  </span>
                )}
              </div>
              <span style={{ flex: 'none', paddingTop: 2 }}>
                {item.hasErr ? (
                  <AlertTriangle size={12} strokeWidth={1.75} style={{ color: 'var(--status-error)' }} aria-label="Overflow" />
                ) : item.isApproved ? (
                  <Check size={12} strokeWidth={2} style={{ color: 'var(--status-ok)' }} aria-label="Approved" />
                ) : (
                  <span
                    style={{
                      display: 'inline-block',
                      width: 6,
                      height: 6,
                      borderRadius: '50%',
                      background: item.translation ? 'var(--status-warn)' : 'var(--border-strong)',
                    }}
                  />
                )}
              </span>
            </button>
          ))
        )}

        <HfDisclosureCard
          title="Translation options"
          icon={<SlidersHorizontal size={15} strokeWidth={1.5} />}
          open={settingsOpen}
          onToggle={() => setSettingsOpen(v => !v)}
        >
          <HfToggle
            label="Hanya kosong / berubah"
            checked={onlyEmptyOrChanged}
            disabled={disabled}
            onChange={onOnlyEmptyOrChanged}
          />
          <HfToggle
            label="Include free-floating text"
            checked={includeFreeText}
            disabled={disabled}
            onChange={onIncludeFreeText}
          />
          {onOpenGlossary && (
            <HfButton variant="secondary" onClick={onOpenGlossary} style={{ width: '100%' }}>
              <BookMarked size={14} strokeWidth={1.5} aria-hidden="true" />
              <span>Glosarium Seri</span>
            </HfButton>
          )}
          <HfButton variant="secondary" onClick={onOpenSettings} style={{ width: '100%' }}>
            <Settings2 size={14} strokeWidth={1.5} aria-hidden="true" />
            <span>API &amp; Glossary Settings</span>
          </HfButton>
        </HfDisclosureCard>
      </div>

      {onOpenManualBridge && (
        <div className="hf-mb-inspector-foot">
          <button
            type="button"
            className="hf-mb-entry-btn"
            disabled={disabled || translateBusy}
            onClick={onOpenManualBridge}
          >
            <span className="hf-mb-entry-left">
              <FileText size={15} strokeWidth={1.5} className="hf-mb-entry-icon" aria-hidden="true" />
              <span>Manual Bridge (.txt)</span>
            </span>
            <ChevronRight size={14} strokeWidth={1.5} className="hf-mb-entry-chevron" aria-hidden="true" />
          </button>
        </div>
      )}
    </>
  );
}
