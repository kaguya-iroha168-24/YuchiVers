import { useEffect, useState } from 'react';
import { BookMarked, Check, Loader2, Plus, Trash2, X } from 'lucide-react';
import type { Api, GlossaryStore, SeriesGlossary } from '../api';
import { ModalFrame } from './PreferencesDialog';

export function GlossaryDialog({
  api,
  onClose,
}: {
  api: Api;
  onClose: () => void;
}) {
  const [store, setStore] = useState<GlossaryStore>({ activeId: null, series: [] });
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [matchedId, setMatchedId] = useState<string | null>(null);
  const [activeChapterName, setActiveChapterName] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [statusMsg, setStatusMsg] = useState('');
  const [error, setError] = useState('');

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    void api
      .getGlossaries()
      .then(res => {
        if (cancelled) return;
        const nextStore: GlossaryStore = {
          activeId: res.activeId ?? null,
          series: Array.isArray(res.series) ? res.series : [],
        };
        setStore(nextStore);
        setMatchedId(res.matchedSeriesId ?? null);
        setActiveChapterName(res.activeChapterName ?? null);
        setSelectedId(res.matchedSeriesId || nextStore.series[0]?.id || null);
      })
      .catch(err => {
        if (!cancelled) setError(err instanceof Error ? err.message : 'Gagal memuat glosarium');
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [api]);

  const activeSeries: SeriesGlossary | null =
    store.series.find(s => s.id === selectedId) ?? null;

  const updateSeries = (id: string, patch: Partial<SeriesGlossary>) => {
    setStore(prev => ({
      ...prev,
      series: prev.series.map(s => (s.id === id ? { ...s, ...patch } : s)),
    }));
    setStatusMsg('');
  };

  const addSeries = () => {
    const newId = `gl_${Date.now().toString(36)}`;
    const defaultName = activeChapterName
      ? activeChapterName.replace(/\b(?:vol|ch|chapter|bab)\b.*$/i, '').trim() || activeChapterName
      : 'Seri Baru';
    const next: SeriesGlossary = {
      id: newId,
      name: defaultName,
      keywords: [],
      pronounsNote: 'aku/kamu santai',
      terms: [{ source: '', target: '', note: '' }],
    };
    setStore(prev => ({ ...prev, series: [...prev.series, next] }));
    setSelectedId(newId);
    setStatusMsg('');
  };

  const deleteSeries = (id: string) => {
    setStore(prev => {
      const remaining = prev.series.filter(s => s.id !== id);
      const nextActive = prev.activeId === id ? null : prev.activeId;
      if (selectedId === id) {
        setSelectedId(remaining[0]?.id ?? null);
      }
      return { activeId: nextActive, series: remaining };
    });
    setStatusMsg('');
  };

  const handleSave = async () => {
    setSaving(true);
    setError('');
    setStatusMsg('');
    try {
      const res = await api.saveGlossaries(store);
      setStore({ activeId: res.activeId ?? null, series: res.series ?? [] });
      setMatchedId(res.matchedSeriesId ?? null);
      setStatusMsg('Glosarium tersimpan & aktif otomatis untuk Translate & Manual Bridge.');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal menyimpan glosarium');
    } finally {
      setSaving(false);
    }
  };

  const modeValue = store.activeId === '__none__' ? '__none__' : store.activeId || '__auto__';

  return (
    <ModalFrame title="Glosarium Seri" onClose={onClose} className="atelier-settings-modal">
      <div className="w-[740px] max-w-[95vw] max-h-[calc(100dvh-44px)] bg-[#13161E] border border-[#232730] rounded-xl shadow-2xl overflow-hidden flex flex-col text-[#F3F4F6]">
        <div className="h-[48px] px-4 border-b border-[#20242F] flex items-center justify-between bg-[#111319] shrink-0">
          <div className="flex items-center gap-2">
            <BookMarked size={16} className="text-[var(--accent)]" />
            <h2 className="text-[13px] font-semibold m-0">Glosarium per Seri</h2>
            {activeChapterName && (
              <span className="text-[11px] text-[#8A909E] font-mono truncate max-w-[260px]">
                · {activeChapterName}
              </span>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Tutup Glosarium"
            className="w-7 h-7 rounded-md grid place-items-center text-[#8A909E] hover:text-white hover:bg-[#1E222D] bg-transparent border-0 cursor-pointer"
          >
            <X size={15} />
          </button>
        </div>

        <div className="px-4 py-2.5 border-b border-[#20242F] bg-[#10131A] flex items-center justify-between gap-3 flex-wrap">
          <div className="flex items-center gap-2 text-[12px]">
            <span className="text-[#9CA3AF]">Mode aktif:</span>
            <select
              value={modeValue}
              onChange={e => {
                const v = e.target.value;
                setStore(prev => ({ ...prev, activeId: v === '__auto__' ? null : v }));
                setStatusMsg('');
              }}
              className="h-7 px-2 rounded-md bg-[#181C26] border border-[#2C3242] text-[#F3F4F6] text-[12px] outline-none"
            >
              <option value="__auto__">Auto (cocokkan judul/folder chapter)</option>
              <option value="__none__">Nonaktif (tanpa glosarium)</option>
              {store.series.map(s => (
                <option key={s.id} value={s.id}>
                  Kunci: {s.name || 'Tanpa nama'}
                </option>
              ))}
            </select>
          </div>
          {matchedId && (
            <span className="text-[11px] text-[#34D399] font-mono">
              Aktif untuk chapter ini: {store.series.find(s => s.id === matchedId)?.name || matchedId}
            </span>
          )}
        </div>

        {loading ? (
          <div className="p-10 flex items-center justify-center gap-2 text-[12px] text-[#9CA3AF]">
            <Loader2 size={15} className="hf-set-spin" /> Memuat glosarium…
          </div>
        ) : (
          <div className="flex flex-1 min-h-[340px] max-h-[58vh] overflow-hidden">
            {/* Left sidebar: series list */}
            <div className="w-[210px] shrink-0 border-r border-[#20242F] bg-[#101218] p-2.5 flex flex-col gap-2 overflow-y-auto">
              <button
                type="button"
                onClick={addSeries}
                className="h-8 px-2.5 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--on-accent)] text-[12px] font-semibold flex items-center justify-center gap-1.5 border-0 cursor-pointer"
              >
                <Plus size={14} /> Seri Baru
              </button>
              {store.series.length === 0 ? (
                <p className="text-[11px] text-[#8A909E] px-1 m-0 leading-relaxed">
                  Belum ada glosarium. Klik <strong>Seri Baru</strong> untuk menambah nama karakter &amp; aturan panggilan.
                </p>
              ) : (
                store.series.map(s => {
                  const selected = s.id === selectedId;
                  const isMatched = s.id === matchedId;
                  return (
                    <button
                      key={s.id}
                      type="button"
                      onClick={() => setSelectedId(s.id)}
                      className={`w-full text-left px-2.5 py-2 rounded-md border text-[12px] cursor-pointer flex items-center justify-between gap-1 ${
                        selected
                          ? 'bg-[#1D2230] border-[var(--accent)] text-white font-medium'
                          : 'bg-transparent border-transparent text-[#CBD5E1] hover:bg-[#171B26]'
                      }`}
                    >
                      <span className="truncate">{s.name || 'Seri Baru'}</span>
                      <span className="text-[10px] font-mono text-[#8A909E] shrink-0">
                        {isMatched ? '● ' : ''}
                        {s.terms.filter(t => t.source.trim() && t.target.trim()).length}
                      </span>
                    </button>
                  );
                })
              )}
            </div>

            {/* Right editor */}
            <div className="flex-1 p-4 overflow-y-auto flex flex-col gap-3">
              {!activeSeries ? (
                <div className="flex-1 grid place-items-center text-[12px] text-[#8A909E] text-center">
                  Pilih atau buat seri di sebelah kiri untuk mengatur daftar istilah dan nama karakter.
                </div>
              ) : (
                <>
                  <div className="grid grid-cols-2 gap-2.5">
                    <label className="flex flex-col gap-1 text-[11px] text-[#9CA3AF]">
                      <span>Nama Seri</span>
                      <input
                        type="text"
                        value={activeSeries.name}
                        onChange={e => updateSeries(activeSeries.id, { name: e.target.value })}
                        placeholder="Contoh: Shimeji Simulation"
                        className="h-8 px-2.5 rounded-md bg-[#181C26] border border-[#2C3242] text-[12px] text-white outline-none focus:border-[var(--accent)]"
                      />
                    </label>
                    <label className="flex flex-col gap-1 text-[11px] text-[#9CA3AF]">
                      <span>Kata Kunci Folder (pisah koma, opsional)</span>
                      <input
                        type="text"
                        value={activeSeries.keywords.join(', ')}
                        onChange={e =>
                          updateSeries(activeSeries.id, {
                            keywords: e.target.value
                              .split(',')
                              .map(s => s.trim())
                              .filter(Boolean),
                          })
                        }
                        placeholder="shimeji, exvacation"
                        className="h-8 px-2.5 rounded-md bg-[#181C26] border border-[#2C3242] text-[12px] text-white outline-none focus:border-[var(--accent)]"
                      />
                    </label>
                  </div>

                  <label className="flex flex-col gap-1 text-[11px] text-[#9CA3AF]">
                    <span>Aturan Kata Ganti &amp; Gaya Khusus</span>
                    <input
                      type="text"
                      value={activeSeries.pronounsNote}
                      onChange={e => updateSeries(activeSeries.id, { pronounsNote: e.target.value })}
                      placeholder="Contoh: aku/kamu santai, pertahankan -chan dan -senpai"
                      className="h-8 px-2.5 rounded-md bg-[#181C26] border border-[#2C3242] text-[12px] text-white outline-none focus:border-[var(--accent)]"
                    />
                  </label>

                  <div className="flex flex-col gap-1.5">
                    <div className="flex items-center justify-between">
                      <span className="text-[11px] font-semibold text-[#CBD5E1]">
                        Daftar Istilah &amp; Nama Karakter
                      </span>
                      <button
                        type="button"
                        onClick={() =>
                          updateSeries(activeSeries.id, {
                            terms: [...activeSeries.terms, { source: '', target: '', note: '' }],
                          })
                        }
                        className="h-7 px-2 rounded-md bg-[#1B202C] hover:bg-[#242B3B] border border-[#2C3242] text-[11px] text-[#E5E7EB] flex items-center gap-1 cursor-pointer"
                      >
                        <Plus size={12} /> Tambah Baris
                      </button>
                    </div>

                    <div className="flex flex-col gap-1.5">
                      {activeSeries.terms.map((term, idx) => (
                        <div key={idx} className="grid grid-cols-[1fr_1fr_0.9fr_28px] gap-1.5 items-center">
                          <input
                            type="text"
                            value={term.source}
                            onChange={e => {
                              const next = [...activeSeries.terms];
                              next[idx] = { ...next[idx], source: e.target.value };
                              updateSeries(activeSeries.id, { terms: next });
                            }}
                            placeholder="Asli (JP/EN)"
                            className="h-8 px-2 rounded-md bg-[#181C26] border border-[#2B3040] text-[12px] text-white outline-none focus:border-[var(--accent)]"
                          />
                          <input
                            type="text"
                            value={term.target}
                            onChange={e => {
                              const next = [...activeSeries.terms];
                              next[idx] = { ...next[idx], target: e.target.value };
                              updateSeries(activeSeries.id, { terms: next });
                            }}
                            placeholder="Terjemahan (ID)"
                            className="h-8 px-2 rounded-md bg-[#181C26] border border-[#2B3040] text-[12px] text-white outline-none focus:border-[var(--accent)]"
                          />
                          <input
                            type="text"
                            value={term.note}
                            onChange={e => {
                              const next = [...activeSeries.terms];
                              next[idx] = { ...next[idx], note: e.target.value };
                              updateSeries(activeSeries.id, { terms: next });
                            }}
                            placeholder="Catatan (opsional)"
                            className="h-8 px-2 rounded-md bg-[#181C26] border border-[#2B3040] text-[11.5px] text-[#CBD5E1] outline-none focus:border-[var(--accent)]"
                          />
                          <button
                            type="button"
                            aria-label="Hapus istilah"
                            onClick={() => {
                              const next = activeSeries.terms.filter((_, i) => i !== idx);
                              updateSeries(activeSeries.id, { terms: next });
                            }}
                            className="h-8 w-7 rounded-md grid place-items-center bg-transparent hover:bg-[#2A1D24] text-[#8A909E] hover:text-[#FB7185] border-0 cursor-pointer"
                          >
                            <Trash2 size={13} />
                          </button>
                        </div>
                      ))}
                    </div>
                  </div>

                  <div className="pt-2 border-t border-[#20242F] flex justify-end">
                    <button
                      type="button"
                      onClick={() => deleteSeries(activeSeries.id)}
                      className="h-7 px-2.5 rounded-md bg-transparent hover:bg-[#2A1D24] border border-[#3B232B] text-[#FB7185] text-[11px] flex items-center gap-1 cursor-pointer"
                    >
                      <Trash2 size={12} /> Hapus Seri Ini
                    </button>
                  </div>
                </>
              )}
            </div>
          </div>
        )}

        <div className="h-[52px] px-4 border-t border-[#20242F] bg-[#111319] flex items-center justify-between gap-3 shrink-0">
          <div className="text-[11.5px] truncate">
            {error ? (
              <span className="text-[#FB7185]">{error}</span>
            ) : statusMsg ? (
              <span className="text-[#34D399] inline-flex items-center gap-1">
                <Check size={13} /> {statusMsg}
              </span>
            ) : (
              <span className="text-[#8A909E]">
                Otomatis disuntikkan ke prompt Translate API &amp; Manual Bridge.
              </span>
            )}
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={onClose}
              className="h-8 px-3 rounded-md bg-transparent hover:bg-[#1E222D] text-[#CBD5E1] text-[12px] border-0 cursor-pointer"
            >
              Tutup
            </button>
            <button
              type="button"
              disabled={saving || loading}
              onClick={() => void handleSave()}
              className="h-8 px-3.5 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] disabled:opacity-50 text-[var(--on-accent)] text-[12px] font-semibold flex items-center gap-1.5 border-0 cursor-pointer"
            >
              {saving && <Loader2 size={13} className="hf-set-spin" />}
              <span>{saving ? 'Menyimpan…' : 'Simpan Glosarium'}</span>
            </button>
          </div>
        </div>
      </div>
    </ModalFrame>
  );
}
