import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');
const srcAssets = path.join(repoRoot, 'assets');
const studioAssets = path.join(repoRoot, 'android-web/assets');
const androidAssets = path.join(repoRoot, 'android/app/src/main/assets');

function copyDir(from, to) {
  if (!fs.existsSync(from)) return;
  fs.mkdirSync(to, { recursive: true });
  for (const entry of fs.readdirSync(from, { withFileTypes: true })) {
    const src = path.join(from, entry.name);
    const dst = path.join(to, entry.name);
    if (entry.isDirectory()) {
      copyDir(src, dst);
    } else if (entry.isFile()) {
      fs.copyFileSync(src, dst);
    }
  }
}

function copyFile(from, to) {
  if (!fs.existsSync(from)) return;
  fs.mkdirSync(path.dirname(to), { recursive: true });
  fs.copyFileSync(from, to);
}

function cleanDir(dir) {
  if (fs.existsSync(dir)) {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

fs.mkdirSync(androidAssets, { recursive: true });

cleanDir(path.join(androidAssets, 'branding'));
cleanDir(path.join(androidAssets, 'canvases'));

copyDir(path.join(srcAssets, 'covers'), path.join(androidAssets, 'covers'));
copyFile(path.join(studioAssets, 'branding/app-icon-352.webp'), path.join(androidAssets, 'branding/app-icon-352.webp'));
copyDir(path.join(srcAssets, 'canvases'), path.join(androidAssets, 'canvases'));
copyDir(path.join(srcAssets, 'illus'), path.join(androidAssets, 'illus'));

console.log('Synced Oh My Notes visual assets & WebP studio canvases ->', androidAssets);
