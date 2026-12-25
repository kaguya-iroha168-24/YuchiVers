export const PAGE_DRAG_MIME = 'application/x-yuchi-page-id';
export const SUPPORTED_IMPORT_RE = /\.(png|jpe?g|webp|yui|yuipack|yuchiclean|mangaclean|cbz|zip|pdf)$/i;
export const CONTAINER_IMPORT_RE = /\.(yui|yuipack|yuchiclean|mangaclean|cbz|zip|pdf)$/i;

export function naturalSortFiles(files: File[]): File[] {
  return [...files].sort((a, b) => {
    const pathA = (a as unknown as { webkitRelativePath?: string }).webkitRelativePath || a.name;
    const pathB = (b as unknown as { webkitRelativePath?: string }).webkitRelativePath || b.name;
    return pathA.localeCompare(pathB, undefined, { numeric: true, sensitivity: 'base' });
  });
}

export function isExternalFileDrag(dataTransfer: DataTransfer | null | undefined): boolean {
  if (!dataTransfer) return false;
  const types = Array.from(dataTransfer.types || []);
  if (types.includes(PAGE_DRAG_MIME)) return false;
  return types.includes('Files');
}

async function readEntryFiles(entry: FileSystemEntry): Promise<File[]> {
  if (entry.isFile) {
    const file = await new Promise<File>((resolve, reject) => {
      (entry as FileSystemFileEntry).file(resolve, reject);
    });
    return SUPPORTED_IMPORT_RE.test(file.name) ? [file] : [];
  }
  if (entry.isDirectory) {
    const reader = (entry as FileSystemDirectoryEntry).createReader();
    const entries: FileSystemEntry[] = [];
    while (true) {
      const batch = await new Promise<FileSystemEntry[]>((resolve, reject) => {
        reader.readEntries(resolve, reject);
      });
      if (!batch.length) break;
      entries.push(...batch);
    }
    const nested = await Promise.all(entries.map(readEntryFiles));
    return nested.flat();
  }
  return [];
}

export async function extractDroppedFiles(dataTransfer: DataTransfer): Promise<File[]> {
  const items = dataTransfer.items ? Array.from(dataTransfer.items) : [];
  const entries = items
    .map(item => (typeof item.webkitGetAsEntry === 'function' ? item.webkitGetAsEntry() : null))
    .filter((entry): entry is FileSystemEntry => entry !== null);

  if (entries.length > 0 && entries.some(entry => entry.isDirectory)) {
    const nested = await Promise.all(entries.map(readEntryFiles));
    return naturalSortFiles(nested.flat());
  }

  const rawFiles = Array.from(dataTransfer.files || []).filter(file => SUPPORTED_IMPORT_RE.test(file.name));
  return naturalSortFiles(rawFiles);
}
