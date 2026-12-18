import { tx } from '../i18n';
import { api, type BuildArtifactRecord } from '../api';
import { esc } from './format';

type Entry = Pick<BuildArtifactRecord, 'id' | 'filename' | 'sizeBytes' | 'sha256'>;

interface Manifest {
  format: string;
  version: number;
  repoSlug: string;
  gateRunId: string | null;
  warnings: string[];
  files: Entry[];
}

async function verifiedFile(slug: string, file: Entry) {
  const response = await fetch(api.artifactDownloadUrl(slug, file.id));
  if (!response.ok) throw new Error(`${tx("Could not retrieve")} ${file.filename} (${response.status})`);
  const bytes = await response.arrayBuffer();
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  const hex = Array.from(hash, (n) => n.toString(16).padStart(2, '0')).join('');
  if (bytes.byteLength !== file.sizeBytes || file.sha256 !== hex) {
    throw new Error(`${tx("File size or SHA-256 mismatch")} ${file.filename}. ${tx("Archive not created.")}`);
  }
  return new Uint8Array(bytes);
}

async function downloadPackage(slug: string, record: BuildArtifactRecord, button: HTMLButtonElement) {
  if (!crypto.subtle) throw new Error(tx("Use HTTPS or localhost to verify SHA-256."));
  const raw = await verifiedFile(slug, record);
  const manifest: Manifest = JSON.parse(new TextDecoder().decode(raw));
  if (manifest.format !== 'bimbo-factory-package' || manifest.version !== 1 ||
      manifest.repoSlug !== slug || manifest.gateRunId !== (record.gateRunId ?? null)) {
    throw new Error(tx("The package contents differ from the build."));
  }
  if (manifest.warnings.length && !window.confirm(`${manifest.warnings.join('\n')}\n${tx("Download package?")}`)) return;

  const files: Record<string, Uint8Array> = { [record.filename]: raw };
  let n = 0;
  for (const entry of manifest.files) {
    if (!/^[\w.-]+$/.test(entry.filename) || entry.filename.startsWith('.') || entry.filename in files) {
      throw new Error(tx("Invalid or duplicate file name in package."));
    }
    button.textContent = `${tx("Check")} ${++n}/${manifest.files.length}`;
    files[entry.filename] = await verifiedFile(slug, entry);
  }
  button.textContent = tx("Packing…");
  const { zip } = await import('fflate');
  const blob = await new Promise<Blob>((resolve, reject) => {
    zip(files, { level: 4 }, (err, data) => {
      if (err) reject(err);
      else resolve(new Blob([data.slice().buffer], { type: 'application/zip' }));
    });
  });
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = record.filename.replace(/-manifest\.json$/, '.zip');
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 60_000);
}

export function packageButton(record: BuildArtifactRecord | undefined): string {
  return record?.kind === 'manifest'
    ? `<button type="button" class="btn btn-sm btn-primary" data-package="${esc(record.id)}" title="${tx("Download all files and verify SHA-256")}">${tx("Download ZIP")}</button>`
    : '';
}

export function bindPackages(root: HTMLElement, slug: string, records: BuildArtifactRecord[], onError: (message: string) => void) {
  const byId = new Map(records.filter(r => r.kind === 'manifest').map(r => [r.id, r]));
  root.querySelectorAll<HTMLButtonElement>('[data-package]').forEach((button) => {
    const record = byId.get(button.dataset.package ?? '');
    if (!record) return;
    button.addEventListener('click', async () => {
      const label = button.textContent;
      button.disabled = true;
      try {
        await downloadPackage(slug, record, button);
      } catch (error) {
        onError(String(error));
      } finally {
        button.textContent = label;
        button.disabled = false;
      }
    });
  });
}
