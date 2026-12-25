import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const check = process.argv.includes("--check");
execFileSync("node", [join(root, "scripts/gen-migrations.mjs"), ...(check ? ["--check"] : [])], { stdio: "inherit" });
const out = mkdtempSync(join(tmpdir(), "omn-selfhost-"));
try {
  execFileSync(join(root, "node_modules/.bin/wrangler"), ["deploy", "--dry-run", "--minify", "--outdir", out, "-c", "api/wrangler.selfhost.jsonc"], { cwd: root, stdio: "pipe", env: { ...process.env, WRANGLER_SEND_METRICS: "false" } });
  const js = "// Oh My Notes' self-hosted sync server, built by cloud/scripts/build-selfhost.mjs from cloud/api; don't edit.\n// Source: https://github.com/retvyn/oh-my-notes/tree/main/cloud — docs/design/cloud-self-host.md\n" + readFileSync(join(out, "index.js"), "utf8");
  const file = join(root, "selfhost/worker.js");
  if (check) {
    let had = "";
    try { had = readFileSync(file, "utf8"); } catch { }
    if (had !== js) { console.error("cloud/selfhost/worker.js is out of date: npm run build:selfhost"); process.exit(1); }
  } else writeFileSync(file, js);
} finally { rmSync(out, { recursive: true, force: true }); }
