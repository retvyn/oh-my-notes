import { encodeFramed, type Changes, type Head } from "../../shared/api";
import type { Kind } from "../../shared/objects";
import { INLINE_BLOB, type Account } from "./account";
import type { Env } from "./env";
import { blobKey } from "./jobs";

type AccountStub = DurableObjectStub<Account>;

async function fetchBlobs(env: Env, user: string, account: AccountStub, want: Map<string, number>, budget: number, out: [string, Kind, Uint8Array][]) {
  if (!want.size) return;
  const smallShas = [...want.keys()].filter((s) => want.get(s)! <= INLINE_BLOB);
  const held = smallShas.length ? new Map((await account.getSmall(smallShas)).map((o) => [o.sha, new Uint8Array(o.bytes)])) : new Map<string, Uint8Array>();
  let size = 0;
  const r2: string[] = [];
  const picked: ({ sha: string; bytes: Uint8Array } | { sha: string; r2Index: number })[] = [];
  for (const [sha, n] of [...want].sort((a, b) => a[1] - b[1])) {
    if (size + n > budget) break;
    const h = held.get(sha);
    if (h) {
      size += h.length;
      picked.push({ sha, bytes: h });
    } else {
      if (r2.length >= 32) break;
      size += n;
      picked.push({ sha, r2Index: r2.length });
      r2.push(sha);
    }
  }
  const fetched = r2.length
    ? await Promise.all(r2.map(async (sha) => {
      const o = await env.OBJECTS.get(blobKey(user, sha));
      return o ? new Uint8Array(await o.arrayBuffer()) : null;
    }))
    : [];
  for (const p of picked) {
    const b = "bytes" in p ? p.bytes : fetched[p.r2Index];
    if (b) out.push([p.sha, "blob", b]);
  }
}

export async function pull(env: Env, user: string, account: AccountStub, head: Head, from: string | null, to: string | null | undefined, budget: number, extra: object = {}): Promise<Uint8Array> {
  const target = to === undefined ? head.commit : to;
  const sealed = target !== null && from !== target ? await account.sealedCommit(target) : false;
  if (sealed) {
    const got = await account.changesSealed(from, target!);
    const out: [string, Kind, Uint8Array][] = got.objects.map((o) => [o.sha, o.kind, new Uint8Array(o.bytes)]);
    if (got.blobs.length) {
      const sized = await account.sizes(got.blobs);
      const want = new Map<string, number>();
      for (const sha of got.blobs) { const n = sized[sha] ?? 0; if (n <= budget) want.set(sha, n); }
      await fetchBlobs(env, user, account, want, budget, out);
    }
    const answer: Changes = { head, to: target, changes: null };
    return encodeFramed({ ...answer, ...extra }, out);
  }
  const got = from === target ? { changes: [], objects: [] } : await account.changes(from, target);
  const list = got.changes;
  const out: [string, Kind, Uint8Array][] = got.objects.map((o) => [o.sha, o.kind, new Uint8Array(o.bytes)]);
  if (list) {
    const want = new Map<string, number>();
    for (const c of list) if (c.sha && !c.chunks && c.size <= budget) want.set(c.sha, c.size);
    await fetchBlobs(env, user, account, want, budget, out);
  }
  const answer: Changes = { head, to: target, changes: list };
  return encodeFramed({ ...answer, ...extra }, out);
}
