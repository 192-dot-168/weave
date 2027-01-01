// Canonical C_P helical cylinder lattice math, full-history MVP simulator
// (matching `mvp/src/` and `mvp/zk/host/src/sim.rs`), and JSON/JSONL importer.

export function mod(a, m) {
  const r = a % m;
  return r < 0 ? r + m : r;
}

/** Valid r in [0, P) such that l + r ≡ t (mod P). */
export function rFor(t, l, P) {
  return mod(t - l, P);
}

/** Canonical coordinate key. */
export function coordKey(t, l, r) {
  return `${t}:${l}:${r}`;
}

/** Validate (t, l, r) ∈ C_P. */
export function isValidCoord(t, l, r, P) {
  return (
    Number.isInteger(t) &&
    t >= 0 &&
    Number.isInteger(l) &&
    Number.isInteger(r) &&
    l >= 0 &&
    l < P &&
    r >= 0 &&
    r < P &&
    mod(l + r, P) === mod(t, P)
  );
}

/** p_L(t, l, r) = (t - 1, (l - 1) mod P, r) along Right(r). */
export function parentL(c, P) {
  if (c.t <= 0) return null;
  return { t: c.t - 1, l: mod(c.l - 1, P), r: c.r };
}

/** p_R(t, l, r) = (t - 1, l, (r - 1) mod P) along Left(l). */
export function parentR(c, P) {
  if (c.t <= 0) return null;
  return { t: c.t - 1, l: c.l, r: mod(c.r - 1, P) };
}

/** Child along Right(r): (t + 1, (l + 1) mod P, r). */
export function childAlongRight(c, P) {
  return { t: c.t + 1, l: mod(c.l + 1, P), r: c.r };
}

/** Child along Left(l): (t + 1, l, (r + 1) mod P). */
export function childAlongLeft(c, P) {
  return { t: c.t + 1, l: c.l, r: mod(c.r + 1, P) };
}

/** Unrolled horizontal coordinate in [0, 2P - 1]. */
export function unrolledX(t, l, P) {
  return mod(2 * l - t, 2 * P);
}

/** Recover vertex (t, l, r) from lattice column x and layer t. */
export function coordFromTX(t, x, P) {
  if (t < 0) return null;
  const xm = mod(x, 2 * P);
  const sum = xm + mod(t, 2 * P);
  if ((sum & 1) !== 0) return null;
  const l = mod(sum >> 1, P);
  const r = rFor(t, l, P);
  return { t, l, r };
}

export function shortHex(h, n = 8) {
  if (!h) return '—';
  if (h.length <= n * 2 + 2) return h;
  return `${h.slice(0, n)}…${h.slice(-n)}`;
}

// ---------------------------------------------------------------------------
// Deterministic non-cryptographic stand-in digests (ONLY for local SIM mode)
// ---------------------------------------------------------------------------

function mix32(h, v) {
  h ^= v;
  h = Math.imul(h, 0x9e3779b1);
  h ^= h >>> 16;
  h = Math.imul(h, 0x85ebca6b);
  h ^= h >>> 13;
  return h >>> 0;
}

function simHex(domain, payload, bytes) {
  const text = `weave-sim:${domain}:${payload}`;
  const out = new Array(bytes);
  let s1 = 0x243f6a88;
  let s2 = 0x85a308d3;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    s1 = mix32(s1, code + i * 17);
    s2 = mix32(s2, (code << 3) ^ i);
  }
  let state = (s1 ^ mix32(s2, text.length)) >>> 0;
  for (let i = 0; i < bytes; i++) {
    state = mix32(state, i + 0x9e3779b9);
    const b = ((state >>> ((i & 3) * 8)) ^ (s2 >>> (((i + 1) & 3) * 8))) & 0xff;
    out[i] = b.toString(16).padStart(2, '0');
  }
  return out.join('');
}

function simHash(domain, obj) {
  return simHex(domain, typeof obj === 'string' ? obj : JSON.stringify(obj), 32);
}

function simSig(domain, obj) {
  return simHex(domain, typeof obj === 'string' ? obj : JSON.stringify(obj), 64);
}

// ---------------------------------------------------------------------------
// Full-history MVP Simulator (mirrors `mvp/zk/host/src/sim.rs`)
// ---------------------------------------------------------------------------

const USERS = 3;

function demoKeyLabel(seed) {
  return seed === 0xff ? 'omni' : `user-${seed}`;
}

function demoPubkey(seed) {
  return simHash('pubkey', `key-${seed}`);
}

export class MvpWorld {
  constructor(P = 3) {
    this.P = P;
    this.mode = 'sim'; // 'sim' | 'real'
    this.genesis = new Map(); // coordKey -> genesis entry
    this.blocks = new Map(); // coordKey -> block entry
    this.genesisHeader = null;
    this.maxT = 0;
    this.leftPools = [];
    this.rightPools = [];
    this.leftTips = [];
    this.rightTips = [];
    this.nextT = 1;
    this.nextL = 0;
    this.omniPub = demoPubkey(0xff);
    this.vk = Array(8).fill('53494d30').join(' ');
    this.initGenesis();
  }

  initGenesis() {
    const P = this.P;
    this.mode = 'sim';
    this.genesis.clear();
    this.blocks.clear();
    this.maxT = 0;
    this.leftPools = Array.from({ length: P }, () => new Map());
    this.rightPools = Array.from({ length: P }, () => new Map());

    let index = 0;
    for (const side of ['Left', 'Right']) {
      for (let strandIdx = 0; strandIdx < P; strandIdx++) {
        const pool = side === 'Left' ? this.leftPools[strandIdx] : this.rightPools[strandIdx];
        for (let i = 0; i < 2; i++) {
          const ownerIdx = (strandIdx + i) % USERS;
          const id = simHash('genesis-utxo', `${side}:${strandIdx}:${index}`);
          pool.set(id, {
            owner: demoPubkey(ownerIdx),
            ownerLabel: demoKeyLabel(ownerIdx),
            amount: 1000,
          });
          index += 1;
        }
      }
    }

    const vertices = [];
    for (let i = 0; i < P; i++) {
      const l = i;
      const r = mod(P - l, P);
      const leftCommit = this._commitPool('Left', l, this.leftPools[l]);
      const rightCommit = this._commitPool('Right', r, this.rightPools[r]);
      const coord = { t: 0, l, r };
      const hash = simHash('genesis-vertex', { coord, left: leftCommit, right: rightCommit });
      vertices.push({ coord, left: leftCommit, right: rightCommit, hash });
    }

    this.genesisCommit = simHash('genesis', { omni: this.omniPub, vertices });
    this.genesisHeader = { omni: this.omniPub, commit: this.genesisCommit, vertices };

    this.leftTips = new Array(P);
    this.rightTips = new Array(P);
    for (const v of vertices) {
      this.leftTips[v.coord.l] = { t: 0, hash: v.hash, prev: '0'.repeat(64) };
      this.rightTips[v.coord.r] = { t: 0, hash: v.hash, prev: '0'.repeat(64) };

      const allocations = [];
      for (const [id, u] of this.leftPools[v.coord.l].entries()) {
        allocations.push({ side: 'Left', id, owner: u.owner, ownerLabel: u.ownerLabel, amount: u.amount });
      }
      for (const [id, u] of this.rightPools[v.coord.r].entries()) {
        allocations.push({ side: 'Right', id, owner: u.owner, ownerLabel: u.ownerLabel, amount: u.amount });
      }

      this.genesis.set(coordKey(0, v.coord.l, v.coord.r), {
        kind: 'genesis',
        header: {
          coord: v.coord,
          hash: v.hash,
          genesis: this.genesisCommit,
          left: v.left,
          right: v.right,
          omni: this.omniPub,
        },
        allocations,
        transactions: [],
      });
    }

    this.nextT = 1;
    this.nextL = 0;
  }

  _commitPool(side, index, pool) {
    const keys = Array.from(pool.keys()).sort();
    const parts = keys.map((k) => {
      const u = pool.get(k);
      return `${k}:${u.owner}:${u.amount}`;
    });
    return simHash('pool', `${side}:${index}:${parts.join(',')}`);
  }

  _makeTransferTx(pool, fromSide, coord) {
    const entries = Array.from(pool.entries()).slice(0, 2);
    if (entries.length === 0) return null;
    let total = 0;
    const inputs = [];
    const sigSeeds = [];
    for (const [id, utxo] of entries) {
      inputs.push({
        side: fromSide,
        id,
        owner: utxo.owner,
        ownerLabel: utxo.ownerLabel,
        amount: utxo.amount,
      });
      total += utxo.amount;
      sigSeeds.push(utxo.ownerLabel);
    }
    const toSide = fromSide === 'Left' ? 'Right' : 'Left';
    const crossing = Math.ceil(total / 2);
    const outOwner1 = mod(coord.t + coord.l, USERS);
    const outputs = [
      {
        side: toSide,
        owner: demoPubkey(outOwner1),
        ownerLabel: demoKeyLabel(outOwner1),
        amount: crossing,
      },
    ];
    if (total > crossing) {
      const outOwner2 = mod(coord.t + coord.r + 1, USERS);
      outputs.push({
        side: fromSide,
        owner: demoPubkey(outOwner2),
        ownerLabel: demoKeyLabel(outOwner2),
        amount: total - crossing,
      });
    }
    const txid = simHash('sighash', {
      genesis: this.genesisCommit,
      l: coord.l,
      r: coord.r,
      inputs: inputs.map((i) => ({ side: i.side, id: i.id })),
      outputs: outputs.map((o) => ({ side: o.side, owner: o.owner, amount: o.amount })),
    });
    const finalizedOutputs = outputs.map((o, idx) => ({
      ...o,
      id: simHash('utxo', `${txid}:${idx}`),
    }));
    const signatures = sigSeeds.map((lbl, idx) => simSig('owner-sig', `${lbl}:${txid}:${idx}`));
    return { txid, inputs, outputs: finalizedOutputs, signatures };
  }

  _applyTx(tx, leftPool, rightPool) {
    for (const inp of tx.inputs) {
      (inp.side === 'Left' ? leftPool : rightPool).delete(inp.id);
    }
    for (const out of tx.outputs) {
      (out.side === 'Left' ? leftPool : rightPool).set(out.id, {
        owner: out.owner,
        ownerLabel: out.ownerLabel,
        amount: out.amount,
      });
    }
  }

  stepBlock() {
    const P = this.P;
    const t = this.nextT;
    const l = this.nextL;
    const r = rFor(t, l, P);
    const coord = { t, l, r };

    const leftPool = this.leftPools[l];
    const rightPool = this.rightPools[r];

    const txs = [];
    const txL = this._makeTransferTx(leftPool, 'Left', coord);
    if (txL) txs.push(txL);
    const txR = this._makeTransferTx(rightPool, 'Right', coord);
    if (txR) txs.push(txR);

    for (const tx of txs) this._applyTx(tx, leftPool, rightPool);

    const pLTip = this.rightTips[r];
    const pRTip = this.leftTips[l];
    const txsHash = simHash('txs', txs.map((tx) => tx.txid));
    const leftCommit = this._commitPool('Left', l, leftPool);
    const rightCommit = this._commitPool('Right', r, rightPool);
    const parents = [pLTip.hash, pRTip.hash];
    const blockHash = simHash('header', {
      coord,
      genesis: this.genesisCommit,
      parents,
      txs: txsHash,
      left: leftCommit,
      right: rightCommit,
    });
    const signature = simSig('omni-sig', `omni:${blockHash}`);
    const zero = '0'.repeat(64);

    const entry = {
      kind: 'block',
      header: {
        coord,
        hash: blockHash,
        genesis: this.genesisCommit,
        parents,
        txs: txsHash,
        left: leftCommit,
        right: rightCommit,
      },
      signature,
      public: {
        vk: this.vk,
        genesis: this.genesisCommit,
        coord,
        block: blockHash,
        left: leftCommit,
        right: rightCommit,
        p_l: [pLTip.hash, t >= 2 ? pLTip.prev : zero],
        p_r: [pRTip.hash, t >= 2 ? pRTip.prev : zero],
      },
      transactions: txs,
    };

    this.rightTips[r] = { t, hash: blockHash, prev: pLTip.hash };
    this.leftTips[l] = { t, hash: blockHash, prev: pRTip.hash };
    this.blocks.set(coordKey(t, l, r), entry);
    if (t > this.maxT) this.maxT = t;

    this.nextL += 1;
    if (this.nextL >= P) {
      this.nextL = 0;
      this.nextT += 1;
    }
    return entry;
  }

  stepLayer() {
    const targetT = this.nextT;
    let last = null;
    while (this.nextT === targetT) {
      last = this.stepBlock();
    }
    return last;
  }

  get(t, l, r) {
    if (t === 0) return this.genesis.get(coordKey(0, l, r)) || null;
    return this.blocks.get(coordKey(t, l, r)) || null;
  }

  has(t, l, r) {
    if (t === 0) return this.genesis.has(coordKey(0, l, r));
    return this.blocks.has(coordKey(t, l, r));
  }

  latestCoord() {
    let best = null;
    for (const entry of this.blocks.values()) {
      const c = entry.header.coord;
      if (!best || c.t > best.t || (c.t === best.t && c.l > best.l)) best = c;
    }
    if (best) return { ...best };
    const g = this.genesis.values().next().value;
    return g ? { ...g.header.coord } : { t: 0, l: 0, r: 0 };
  }

  totalSupply() {
    let total = 0;
    for (const pool of [...this.leftPools, ...this.rightPools]) {
      for (const u of pool.values()) total += u.amount;
    }
    return total;
  }
}

// ---------------------------------------------------------------------------
// JSON / JSONL importer (supports Sealed blocks or flat records)
// ---------------------------------------------------------------------------

function normalizeHex(val) {
  if (typeof val === 'string') return val;
  if (Array.isArray(val)) return val.map((b) => (b & 0xff).toString(16).padStart(2, '0')).join('');
  return '';
}

function normalizeVk(val) {
  if (typeof val === 'string') return val;
  if (Array.isArray(val)) return val.map((u) => (u >>> 0).toString(16).padStart(8, '0')).join(' ');
  return '';
}

export function normalizeRecord(raw) {
  const rec = raw.block ? { ...raw.block, public: raw.public, metrics: raw.metrics } : raw;
  if (rec.kind === 'genesis' || (rec.coord && rec.coord.t === 0 && !rec.parents)) {
    const c = rec.coord || (rec.header && rec.header.coord);
    return {
      kind: 'genesis',
      header: {
        coord: { t: 0, l: c.l, r: c.r },
        hash: normalizeHex(rec.hash || (rec.header && rec.header.hash)),
        genesis: normalizeHex(rec.genesis || (rec.header && rec.header.genesis)),
        left: normalizeHex(rec.left || (rec.header && rec.header.left)),
        right: normalizeHex(rec.right || (rec.header && rec.header.right)),
        omni: normalizeHex(rec.omni || (rec.header && rec.header.omni)),
      },
      allocations: Array.isArray(rec.allocations) ? rec.allocations : [],
      transactions: [],
    };
  }

  const h = rec.header || rec;
  const c = h.coord;
  if (!c || typeof c.t !== 'number' || typeof c.l !== 'number' || typeof c.r !== 'number') {
    throw new Error('Missing valid header.coord {t, l, r}');
  }
  const pv = rec.public || null;
  const txs = (Array.isArray(rec.transactions) ? rec.transactions : []).map((tx) => ({
    txid: normalizeHex(tx.txid || tx.sighash || ''),
    inputs: (tx.inputs || []).map((inp) => ({
      side: inp.side,
      id: normalizeHex(inp.id),
      owner: inp.owner ? normalizeHex(inp.owner) : undefined,
      ownerLabel: inp.ownerLabel,
      amount: inp.amount,
    })),
    outputs: (tx.outputs || []).map((out) => ({
      side: out.side,
      id: out.id ? normalizeHex(out.id) : undefined,
      owner: normalizeHex(out.owner),
      ownerLabel: out.ownerLabel,
      amount: out.amount,
    })),
    signatures: (tx.signatures || []).map(normalizeHex),
  }));

  return {
    kind: 'block',
    header: {
      coord: { t: c.t, l: c.l, r: c.r },
      hash: normalizeHex(h.hash || (pv && pv.block) || ''),
      genesis: normalizeHex(h.genesis || (pv && pv.genesis) || ''),
      parents: Array.isArray(h.parents) ? h.parents.map(normalizeHex) : ['', ''],
      txs: normalizeHex(h.txs || ''),
      left: normalizeHex(h.left || ''),
      right: normalizeHex(h.right || ''),
    },
    signature: normalizeHex(rec.signature || ''),
    public: pv
      ? {
          vk: normalizeVk(pv.vk),
          genesis: normalizeHex(pv.genesis),
          coord: pv.coord || c,
          block: normalizeHex(pv.block),
          left: normalizeHex(pv.left),
          right: normalizeHex(pv.right),
          p_l: (pv.p_l || []).map(normalizeHex),
          p_r: (pv.p_r || []).map(normalizeHex),
        }
      : null,
    metrics: rec.metrics || raw.metrics || null,
    transactions: txs,
  };
}

export async function parseDumpText(text) {
  const trimmed = text.trim();
  if (!trimmed) throw new Error('Dump is empty');

  let inferredP = 3;
  let genesisHeader = null;
  let source = null;
  const genesisEntries = [];
  const blockEntries = [];

  const pushObj = (obj) => {
    if (!obj || typeof obj !== 'object') return;
    if (Array.isArray(obj.blocks)) {
      if (typeof obj.P === 'number' && obj.P >= 2) inferredP = obj.P;
      if (Array.isArray(obj.genesis)) {
        for (const g of obj.genesis) genesisEntries.push(normalizeRecord({ ...g, kind: 'genesis' }));
      }
      for (const b of obj.blocks) blockEntries.push(normalizeRecord(b));
      return;
    }
    if (obj.kind === 'meta') {
      if (typeof obj.P === 'number' && obj.P >= 2) inferredP = obj.P;
      if (typeof obj.source === 'string') source = obj.source;
      genesisHeader = { omni: normalizeHex(obj.omni), commit: normalizeHex(obj.genesis) };
      return;
    }
    const rec = normalizeRecord(obj);
    if (rec.kind === 'genesis') genesisEntries.push(rec);
    else blockEntries.push(rec);
  };

  if (trimmed.startsWith('[') || (trimmed.startsWith('{') && !trimmed.includes('\n{'))) {
    try {
      const parsed = JSON.parse(trimmed);
      if (Array.isArray(parsed)) parsed.forEach(pushObj);
      else pushObj(parsed);
    } catch {
      for (const line of trimmed.split(/\r?\n/)) {
        const s = line.trim();
        if (s) pushObj(JSON.parse(s));
      }
    }
  } else {
    for (const line of trimmed.split(/\r?\n/)) {
      const s = line.trim();
      if (s) pushObj(JSON.parse(s));
    }
  }

  const world = new MvpWorld(inferredP);
  world.mode = 'real';
  world.source = source;
  world.genesis.clear();
  world.blocks.clear();
  world.genesisHeader = genesisHeader;
  world.maxT = 0;

  for (const g of genesisEntries) {
    world.genesis.set(coordKey(0, g.header.coord.l, g.header.coord.r), g);
  }
  for (const b of blockEntries) {
    const c = b.header.coord;
    world.blocks.set(coordKey(c.t, c.l, c.r), b);
    if (c.t > world.maxT) world.maxT = c.t;
  }
  return { world, count: genesisEntries.length + blockEntries.length };
}

export async function parseDumpFile(file) {
  return parseDumpText(await file.text());
}
