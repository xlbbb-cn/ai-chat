/* 上下文压缩 · 3D 可视化
   store.js : 由 .data/scripts/context-viz-data.cjs 生成（Rust 常量 + chat.db 聚合）
   three    : three.bundle.js（three 0.187，IIFE）
   四个阶段: ① 触发  ② 切分  ③ 摘要与验收  ④ 落地与取回
*/
(function () {
  'use strict';

  const THREE = window.THREE;
  const S = window.__STORE__;
  const $ = (s) => document.querySelector(s);
  if (!THREE || !S) {
    var p = $('#panel');
    if (p) p.innerHTML = '<div class="card">缺少 three.bundle.js 或 store.js</div>';
    return;
  }

  const C = S.consts || {};
  const W = S.window || {};

  // ───────────────────────────── 常量 / 工具 ─────────────────────────────
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const lerp = (a, b, t) => a + (b - a) * t;
  const rnd = (a, b) => a + Math.random() * (b - a);
  const gauss = () => { const u = 1 - Math.random(), v = Math.random(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(6.2831853071 * v); };
  const norm3 = (v) => { const l = Math.hypot(v[0], v[1], v[2]) || 1; return [v[0] / l, v[1] / l, v[2] / l]; };
  const esc = (s) => String(s == null ? '' : s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const fmt = (n) => Number(n || 0).toLocaleString('en-US');
  const pad2 = (n) => (n < 10 ? '0' + n : '' + n);
  const pct2 = (x) => (x * 100).toFixed(2) + '%';

  // 色板（对应 index.html 的 :root 变量）
  const HEX = {
    core: 0x9fe6ff, blue: 0x8fb4ff, gold: 0xffd166, green: 0x7ee787,
    purple: 0xc792ea, pink: 0xff7b9c, orange: 0xff9e6b, red: 0xff6b6b,
    slate: 0x8fa8cf, white: 0xebf4ff,
  };
  const CAT_COLOR = {
    system: HEX.core, skills: HEX.blue, summary: HEX.gold,
    history: HEX.slate, todo: HEX.purple, tail: HEX.pink, user: HEX.white,
  };
  const CAT_HEX = {
    system: '#9fe6ff', skills: '#8fb4ff', summary: '#ffd166',
    history: '#8fa8cf', todo: '#c792ea', tail: '#ff7b9c', user: '#ebf4ff',
  };
  const CAT_LABEL = {
    system: 'system prompt', skills: 'INTERNAL CONTEXT · pinned', summary: '已有摘要',
    history: '可压缩历史', todo: 'todo 块', tail: '每轮脚手架', user: '用户消息',
  };

  // ───────────────────────────── 渲染器 / 相机 ─────────────────────────────
  const canvas = $('#gl');
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: false });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.setClearColor(0x04060c, 1);

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(52, 1, 0.5, 6000);

  const cam = { r: 50, theta: 0.5, phi: 1.24, tx: 0, ty: 0, tz: 0 };
  const goal = { r: 50, theta: 0.5, phi: 1.24, tx: 0, ty: 0, tz: 0 };

  const TAPE_Z = -70;
  const STAGE_CAM = [
    { r: 58, phi: 1.22, theta: 0.52, tx: 0, ty: 1, tz: 0 },
    { r: 96, phi: 1.18, theta: 0.22, tx: 0, ty: 1, tz: TAPE_Z },
    { r: 74, phi: 1.30, theta: 0.66, tx: 18, ty: 13, tz: TAPE_Z },
    { r: 104, phi: 1.10, theta: 0.30, tx: 0, ty: -2, tz: TAPE_Z },
  ];

  function applyCamera() {
    const sp = Math.sin(cam.phi);
    camera.position.set(
      cam.tx + cam.r * sp * Math.sin(cam.theta),
      cam.ty + cam.r * Math.cos(cam.phi),
      cam.tz + cam.r * sp * Math.cos(cam.theta)
    );
    camera.lookAt(cam.tx, cam.ty, cam.tz);
  }

  // ───────────────────────────── 工具函数：光斑贴图 / 标签 ─────────────────────────────
  let _glow = null;
  function glowTex() {
    if (_glow) return _glow;
    const c = document.createElement('canvas'); c.width = c.height = 64;
    const x = c.getContext('2d');
    const g = x.createRadialGradient(32, 32, 0, 32, 32, 32);
    g.addColorStop(0, 'rgba(255,255,255,1)');
    g.addColorStop(0.35, 'rgba(255,255,255,.55)');
    g.addColorStop(1, 'rgba(255,255,255,0)');
    x.fillStyle = g; x.fillRect(0, 0, 64, 64);
    _glow = new THREE.CanvasTexture(c);
    return _glow;
  }

  function makeLabel(text, hex, worldHeight) {
    const pad = 18;
    const probe = document.createElement('canvas').getContext('2d');
    const font = '600 42px "Segoe UI",system-ui,"Microsoft YaHei",sans-serif';
    probe.font = font;
    const tw = Math.ceil(probe.measureText(text).width);
    const c = document.createElement('canvas');
    c.width = tw + pad * 2; c.height = 74;
    const x = c.getContext('2d');
    x.font = font;
    x.textBaseline = 'middle';
    x.shadowColor = hex; x.shadowBlur = 14;
    x.fillStyle = 'rgba(255,255,255,.92)';
    x.fillText(text, pad, 40);
    const tex = new THREE.CanvasTexture(c);
    tex.minFilter = THREE.LinearFilter;
    const spr = new THREE.Sprite(new THREE.SpriteMaterial({
      map: tex, transparent: true, depthTest: false, depthWrite: false,
      opacity: 0.9, blending: THREE.AdditiveBlending,
    }));
    const h = worldHeight || 2.1;
    spr.scale.set(h * c.width / c.height, h, 1);
    return spr;
  }

  // ───────────────────────────── 星野 ─────────────────────────────
  (function stars() {
    const N = 850;
    const pos = new Float32Array(N * 3);
    for (let i = 0; i < N; i++) {
      const d = norm3([gauss(), gauss(), gauss()]);
      const r = rnd(360, 1000);
      pos[i * 3] = d[0] * r; pos[i * 3 + 1] = d[1] * r; pos[i * 3 + 2] = d[2] * r + TAPE_Z * 0.5;
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    const m = new THREE.PointsMaterial({
      map: glowTex(), size: 2.0, sizeAttenuation: true, color: 0x7ea8d8,
      transparent: true, opacity: 0.30, blending: THREE.AdditiveBlending, depthWrite: false,
    });
    scene.add(new THREE.Points(g, m));
  })();

  // ═════════════════════════════ ② / ③ / ④ 的主角：prompt 的「带子」 ═════════════════════════════
  // 一条消息 = 一块 slab；宽度 ∝ 估算 token 量（4 字符 ≈ 1 token）。
  // 顺序就是 build_initial_messages 的真实布局：pinned → 摘要 → 历史 → todo → tail → 最后的用户消息。

  const TAPE = [];
  (function buildTape() {
    const push = (cat, tok, label, kind) =>
      TAPE.push({ idx: TAPE.length, cat, tok, base: tok, label, kind: kind || cat });

    push('system', 900, 'system prompt（工具表 + 规则）');
    push('skills', 640, 'INTERNAL CONTEXT · 技能与工作区规则');
    push('skills', 420, 'INTERNAL CONTEXT · 最小化规则');
    push('summary', 1350, 'INTERNAL CONTEXT · SESSION SUMMARY（上一版）');

    const seq = [
      ['user', 420], ['assistant', 380], ['call', 250], ['tool', 5200], ['assistant', 600],
      ['user', 340], ['assistant', 480], ['call', 240], ['tool', 7400], ['assistant', 800],
      ['user', 300], ['assistant', 420], ['call', 210], ['tool', 3600], ['assistant', 640],
      ['user', 280], ['assistant', 380], ['call', 190], ['tool', 9000], ['assistant', 700],
      ['user', 320], ['assistant', 460], ['call', 200], ['tool', 6800], ['assistant', 560],
      ['user', 300], ['assistant', 420], ['call', 180], ['tool', 2400], ['assistant', 640],
      ['user', 380], ['assistant', 520], ['tool', 1500],
    ];
    const NAME = { user: 'user 消息', assistant: 'assistant 回复', call: 'assistant · tool_calls', tool: 'tool 结果（rollled into 摘要）' };
    for (const [kind, tok] of seq) push('history', tok, NAME[kind] || kind, kind);

    push('todo', 320, 'INTERNAL CONTEXT · ACTIVE TODO LIST');
    push('tail', 260, 'INTERNAL CONTEXT · MISSION RESULTS');
    push('tail', 210, 'INTERNAL CONTEXT · THIS TURN');
    push('user', 260, '最后一条用户消息（本轮指令）');
  })();

  const TAPE_HEAD_END = TAPE.findIndex((t) => t.cat === 'history'); // pinned + summary 的终点
  const TAPE_STATIC_BASE = TAPE.slice(0, TAPE_HEAD_END).reduce((a, t) => a + t.base, 0);
  const TAPE_TOTAL_BASE = TAPE.reduce((a, t) => a + t.base, 0);
  const HIST = TAPE.filter((t) => t.cat === 'history');
  const LAST_TOOL = HIST[HIST.length - 1]; // 滑块 = 「最近一条工具输出」的大小

  // 布局：宽度 ∝ token，整条带子居中
  const GAP = 0.16;
  (function layoutTape() {
    let total = 0;
    for (const t of TAPE) { t.w = Math.max(0.52, 104 * t.base / TAPE_TOTAL_BASE); total += t.w + GAP; }
    let x = -(total - GAP) / 2;
    for (const t of TAPE) {
      t.x0 = x; t.cx = x + t.w / 2; t.x1 = x + t.w;
      t.home = { x: t.cx, y: 0, z: 0 };
      x += t.w + GAP;
    }
  })();

  const tapeGroup = new THREE.Group();
  tapeGroup.position.z = TAPE_Z;
  scene.add(tapeGroup);

  const slabGeo = new THREE.BoxGeometry(1, 1, 1);
  const slabs = [];
  for (const t of TAPE) {
    const mat = new THREE.MeshBasicMaterial({
      color: CAT_COLOR[t.cat], transparent: true, opacity: 0.92,
    });
    const m = new THREE.Mesh(slabGeo, mat);
    m.scale.set(t.w, 3.1, 2.6);
    m.position.set(t.cx, 0, 0);
    m.userData.slab = t;
    tapeGroup.add(m);
    t.mesh = m;
    slabs.push(m);
  }

  // 底部轨道线
  (function rail() {
    const w = TAPE[TAPE.length - 1].x1 - TAPE[0].x0 + 3;
    const pts = [new THREE.Vector3(-w / 2, -2.3, 0), new THREE.Vector3(w / 2, -2.3, 0)];
    const g = new THREE.BufferGeometry().setFromPoints(pts);
    tapeGroup.add(new THREE.Line(g, new THREE.LineBasicMaterial({
      color: 0x3f6fae, transparent: true, opacity: 0.5, blending: THREE.AdditiveBlending, depthWrite: false,
    })));
  })();

  // 切分标记（保留窗的起点）—— 一条竖线 + 标签
  const splitMark = new THREE.Group();
  (function () {
    const g = new THREE.BufferGeometry().setFromPoints([
      new THREE.Vector3(0, -3.6, 0), new THREE.Vector3(0, 3.6, 0),
    ]);
    const line = new THREE.Line(g, new THREE.LineBasicMaterial({
      color: 0x7ee787, transparent: true, opacity: 0.85, blending: THREE.AdditiveBlending, depthWrite: false,
    }));
    splitMark.add(line);
    const lab = makeLabel('保留窗（verbatim）→', '#7ee787', 1.5);
    lab.position.set(7.4, 5.0, 0);
    splitMark.add(lab);
    splitMark.position.z = TAPE_Z;
    scene.add(splitMark);
  })();

  // 边界锚点（older 的最后 3 条，被压进 boundary_text 做校验）
  const anchorDots = [];
  for (let i = 0; i < 3; i++) {
    const d = new THREE.Mesh(new THREE.SphereGeometry(0.42, 12, 8),
      new THREE.MeshBasicMaterial({ color: HEX.gold, transparent: true, opacity: 0.95 }));
    d.visible = false;
    tapeGroup.add(d);
    anchorDots.push(d);
  }

  // 切分几何：deeper_keep_recent + is_clean_split_boundary 的浏览器侧复算
  function isClean(msg) { return msg.kind !== 'tool' && msg.kind !== 'call'; }

  function computeSplit(toolTok) {
    // 把「最近一条工具输出」调到 toolTok，其余消息保持 base 大小；
    const toks = TAPE.map((t) => (t === LAST_TOOL ? toolTok : t.base));
    const total = toks.reduce((a, b) => a + b, 0);
    const budget = Math.max(
      C.CONTEXT_KEEP_MIN_TOKENS || 6000,
      (total - TAPE_STATIC_BASE) / (C.CONTEXT_KEEP_SHRINK_DIVISOR || 3)
    );
    let keep = 0, used = 0;
    for (let i = toks.length - 1; i >= 0 && keep < (C.CONTEXT_KEEP_RECENT_MESSAGES || 12); i--) {
      if (keep > 0 && used + toks[i] > budget) break;
      used += toks[i]; keep++;
    }
    keep = Math.max(2, Math.min(keep, toks.length));

    // split 把这 K 条应用到 compressible（历史）的尾部；再对齐干净轮次边界
    let floor = Math.max(0, HIST.length - keep);
    let idx = floor;
    while (idx < HIST.length && !isClean(HIST[idx])) idx++;
    if (idx >= HIST.length) {
      let back = -1;
      for (let i = floor - 1; i >= 0; i--) { if (isClean(HIST[i])) { back = i; break; } }
      idx = back >= 0 ? back : HIST.length;
    }
    return { total, budget: Math.round(budget), keep, boundary: idx }; // boundary = HIST 的切点
  }

  let split = { keep: 12, boundary: HIST.length, budget: 0, total: 0 };
  let toolLastTok = 1500;
  let stage = 0;
  let splitLive = false; // ② 之后带子是否已经按切分着色

  function paintTape() {
    for (const t of TAPE) {
      const mat = t.mesh.material;
      if (t.cat === 'history' && splitLive) {
        const hi = HIST.indexOf(t);
        mat.color.setHex(hi < split.boundary ? HEX.orange : HEX.green);
        mat.opacity = 0.94;
      } else {
        mat.color.setHex(CAT_COLOR[t.cat]);
        mat.opacity = t.cat === 'system' || t.cat === 'skills' ? 0.72 : 0.92;
      }
    }
  }

  function updateSplit(toolTok) {
    toolLastTok = toolTok;
    split = computeSplit(toolTok);
    splitLive = true;
    paintTape();
    // 边界竖线 / 锚点
    const cut = split.boundary;
    if (cut > 0 && cut < HIST.length) {
      const x = (HIST[cut].x0 + HIST[cut - 1].x1) / 2 - GAP / 2;
      splitMark.position.x = x;
      splitMark.visible = true;
      const anchors = HIST.slice(Math.max(0, cut - 3), cut);
      anchorDots.forEach((d, i) => {
        const a = anchors[anchors.length - 1 - i] || anchors[i];
        if (i < anchors.length && a) {
          d.position.set(a.cx, 3.4, 1.6); d.visible = true;
        } else d.visible = false;
      });
    } else {
      splitMark.visible = false;
      anchorDots.forEach((d) => { d.visible = false; });
    }
    return split;
  }

  // ═════════════════════════════ ① 触发：上下文「水位」 ═════════════════════════════

  const TANK = { r: 7.4, h: 30, y0: -15 };
  const tankGroup = new THREE.Group();
  scene.add(tankGroup);

  // 外壳：一个线框圆柱
  tankGroup.add(new THREE.Mesh(
    new THREE.CylinderGeometry(TANK.r, TANK.r, TANK.h, 40, 12, true),
    new THREE.MeshBasicMaterial({ color: 0x2b70b8, wireframe: true, transparent: true, opacity: 0.10 })
  ));

  // 内容物（水）
  const fillGeo = new THREE.CylinderGeometry(TANK.r - 0.35, TANK.r - 0.35, 1, 40, 1, true);
  fillGeo.translate(0, 0.5, 0);
  const fill = new THREE.Mesh(fillGeo, new THREE.MeshBasicMaterial({
    color: 0x1f6fd0, transparent: true, opacity: 0.26, side: THREE.DoubleSide, depthWrite: false,
  }));
  fill.position.y = TANK.y0;
  tankGroup.add(fill);

  const surfaceRing = new THREE.Mesh(
    new THREE.TorusGeometry(TANK.r - 0.32, 0.055, 6, 90),
    new THREE.MeshBasicMaterial({ color: 0x8fe2ff, transparent: true, opacity: 0.8, blending: THREE.AdditiveBlending, depthWrite: false })
  );
  surfaceRing.rotation.x = Math.PI / 2;
  tankGroup.add(surfaceRing);

  const surfaceDisc = new THREE.Mesh(
    new THREE.CircleGeometry(TANK.r - 0.35, 40),
    new THREE.MeshBasicMaterial({ color: 0x59c8ff, transparent: true, opacity: 0.30, blending: THREE.AdditiveBlending, depthWrite: false, side: THREE.DoubleSide })
  );
  surfaceDisc.rotation.x = -Math.PI / 2;
  tankGroup.add(surfaceDisc);

  // 漂浮的 token 点
  const tokenMat = new THREE.ShaderMaterial({
    uniforms: {
      uTime: { value: 0 },
      uLevel: { value: 0.5 },
      uPixelRatio: { value: renderer.getPixelRatio() },
    },
    vertexShader: [
      'attribute float aY;',
      'attribute float aPhase;',
      'uniform float uTime;',
      'uniform float uLevel;',
      'uniform float uPixelRatio;',
      'varying float vA;',
      'void main() {',
      '  vec3 p = position;',
      '  p.y = mod(aY + uTime * 1.4, 30.0) - 15.0;',
      '  vA = step(p.y, -15.0 + 30.0 * uLevel) * (0.35 + 0.35 * sin(uTime * 2.0 + aPhase));',
      '  vec4 mv = modelViewMatrix * vec4(p, 1.0);',
      '  gl_PointSize = clamp(2.4 * uPixelRatio * 170.0 / max(-mv.z, 1.0), 1.0, 22.0);',
      '  gl_Position = projectionMatrix * mv;',
      '}',
    ].join('\n'),
    fragmentShader: [
      'varying float vA;',
      'void main() {',
      '  vec2 c = gl_PointCoord - 0.5;',
      '  float d = length(c);',
      '  if (d > 0.5) discard;',
      '  gl_FragColor = vec4(vec3(0.45, 0.82, 1.0), vA * smoothstep(0.5, 0.05, d));',
      '}',
    ].join('\n'),
    transparent: true, depthWrite: false, blending: THREE.AdditiveBlending,
  });
  (function tokens() {
    const N = 700;
    const pos = new Float32Array(N * 3);
    const aY = new Float32Array(N);
    const aPh = new Float32Array(N);
    for (let i = 0; i < N; i++) {
      const a = Math.random() * 6.2832;
      const r = Math.sqrt(Math.random()) * (TANK.r - 0.9);
      pos[i * 3] = Math.cos(a) * r; pos[i * 3 + 1] = 0; pos[i * 3 + 2] = Math.sin(a) * r;
      aY[i] = Math.random() * 30;
      aPh[i] = Math.random() * 6.2832;
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    g.setAttribute('aY', new THREE.BufferAttribute(aY, 1));
    g.setAttribute('aPhase', new THREE.BufferAttribute(aPh, 1));
    tankGroup.add(new THREE.Points(g, tokenMat));
  })();

  // 两条阈值环（0.8 / 0.9）+ 溢出线
  const ring80 = new THREE.Mesh(
    new THREE.TorusGeometry(TANK.r + 0.5, 0.06, 6, 120),
    new THREE.MeshBasicMaterial({ color: HEX.gold, transparent: true, opacity: 0.8, blending: THREE.AdditiveBlending, depthWrite: false })
  );
  ring80.rotation.x = Math.PI / 2;
  ring80.position.y = TANK.y0 + TANK.h * (C.CONTEXT_COMPRESSION_THRESHOLD || 0.8);
  tankGroup.add(ring80);

  const ring90 = new THREE.Mesh(
    new THREE.TorusGeometry(TANK.r + 0.5, 0.06, 6, 120),
    new THREE.MeshBasicMaterial({ color: HEX.pink, transparent: true, opacity: 0.8, blending: THREE.AdditiveBlending, depthWrite: false })
  );
  ring90.rotation.x = Math.PI / 2;
  ring90.position.y = TANK.y0 + TANK.h * (C.CONTEXT_PRECHECK_RATIO || 0.9);
  tankGroup.add(ring90);

  const tankLabels = [];
  (function () {
    const l80 = makeLabel(
      (C.CONTEXT_COMPRESSION_THRESHOLD || 0.8) + ' · 响应后压缩', '#ffd166', 1.6);
    l80.position.set(TANK.r + 7.4, ring80.position.y, 0);
    scene.add(l80); tankLabels.push(l80);

    const l90 = makeLabel(
      (C.CONTEXT_PRECHECK_RATIO || 0.9) + ' · 预测式预检', '#ff7b9c', 1.6);
    l90.position.set(TANK.r + 7.4, ring90.position.y, 0);
    scene.add(l90); tankLabels.push(l90);

    const lTop = makeLabel('溢出 → 反应式恢复', '#ff7b9c', 1.5);
    lTop.position.set(TANK.r + 7.4, TANK.y0 + TANK.h - 0.6, 0);
    scene.add(lTop); tankLabels.push(lTop);

    const lBase = makeLabel('0 · 空', '#8fa4c4', 1.4);
    lBase.position.set(TANK.r + 7.4, TANK.y0, 0);
    scene.add(lBase); tankLabels.push(lBase);
  })();

  // 用量（滑块控制）+ 平滑
  let usageTarget = 0.62;
  let usage = 0.62;

  function applyUsage(v) {
    usageTarget = clamp(v, 0.2, 1.1);
  }

  function refreshTank() {
    const lv = clamp(usage, 0, 1.06);
    const h = Math.min(lv, 1) * TANK.h;
    fill.scale.y = Math.max(0.001, h);
    surfaceRing.position.y = TANK.y0 + h;
    surfaceDisc.position.y = TANK.y0 + h + 0.02;
    tokenMat.uniforms.uLevel.value = lv;
  }

  function triggerOf(u) {
    if (u > 1.0) return {
      key: 'overflow', name: '① 溢出 → 反应式恢复',
      detail: 'provider 报 context overflow → 保留窗降到 ' + (C.CONTEXT_REACTIVE_KEEP_RECENT_MESSAGES || 6) +
        ' 条、只重试一次；成功后再按 0.8 正常走。',
    };
    if (u >= (C.CONTEXT_PRECHECK_RATIO || 0.9)) return {
      key: 'precheck', name: '② 预测式预检（precheck）',
      detail: '请求前估算 ≥ ' + (C.CONTEXT_PRECHECK_RATIO || 0.9) + ' × 窗口 → 先压再发，别让这一轮撞上溢出。',
    };
    if (u >= (C.CONTEXT_COMPRESSION_THRESHOLD || 0.8)) return {
      key: 'post', name: '③ 响应后压缩',
      detail: '本轮真实用量 ≥ ' + (C.CONTEXT_COMPRESSION_THRESHOLD || 0.8) + ' × 窗口 → 下一轮前压（compress_for_switch 同款路径）。',
    };
    return { key: 'idle', name: '④ 不动', detail: '水位低于 ' + (C.CONTEXT_COMPRESSION_THRESHOLD || 0.8) + ' → 什么都不做。' };
  }

  // ═════════════════════════════ ③ 摘要与验收 ═════════════════════════════

  const CORE_POS = new THREE.Vector3(0, 14.5, TAPE_Z);

  const sumGroup = new THREE.Group();
  scene.add(sumGroup);

  // 核心（摘要请求）
  const core = new THREE.Mesh(
    new THREE.IcosahedronGeometry(2.4, 1),
    new THREE.MeshBasicMaterial({ color: 0xffd166, wireframe: true, transparent: true, opacity: 0.6 })
  );
  core.position.copy(CORE_POS);
  sumGroup.add(core);

  const coreGlow = new THREE.Sprite(new THREE.SpriteMaterial({
    map: glowTex(), color: 0xffd166, transparent: true, opacity: 0.45,
    blending: THREE.AdditiveBlending, depthWrite: false,
  }));
  coreGlow.scale.set(15, 15, 1);
  coreGlow.position.copy(CORE_POS);
  sumGroup.add(coreGlow);

  // 七个段（SUMMARY_SECTION_TITLES）
  const sectionBeads = [];
  (S.sections || []).forEach((title, i) => {
    const a = (i / Math.max(1, S.sections.length)) * 6.2831853 - 1.57;
    const m = new THREE.Mesh(
      new THREE.OctahedronGeometry(0.62, 0),
      new THREE.MeshBasicMaterial({ color: 0xffe1a0, transparent: true, opacity: 0.8 })
    );
    m.position.set(CORE_POS.x + Math.cos(a) * 5.2, CORE_POS.y + 1.6, CORE_POS.z + Math.sin(a) * 5.2);
    m.userData.tipHtml = '<div class="k">段 ' + (i + 1) + '</div><div class="t">' + esc(title) + '</div>';
    sumGroup.add(m);
    sectionBeads.push(m);
  });

  // 六道闸门
  const GATE_N = 6;
  const gates = [];
  for (let i = 0; i < GATE_N; i++) {
    const m = new THREE.Mesh(
      new THREE.BoxGeometry(0.34, 4.2, 0.34),
      new THREE.MeshBasicMaterial({ color: 0x44608f, transparent: true, opacity: 0.85 })
    );
    m.position.set(10 + i * 5.2, CORE_POS.y, CORE_POS.z);
    m.userData.gate = i;
    sumGroup.add(m);
    gates.push(m);
  }
  const gateLabel = makeLabel('6 道闸门', '#9fe6ff', 1.5);
  gateLabel.position.set(10 + 2.5 * 5.2, CORE_POS.y + 4.6, CORE_POS.z);
  sumGroup.add(gateLabel);

  // 出口：通过 → 金色摘要 slab（clip_summary 8k）；拒收 → 机械行账本
  const acceptGroup = new THREE.Group();
  (function () {
    const box = new THREE.Mesh(new THREE.BoxGeometry(4.2, 2.2, 2.2),
      new THREE.MeshBasicMaterial({ color: HEX.gold, transparent: true, opacity: 0.95 }));
    box.position.set(CORE_POS.x + 45, CORE_POS.y, CORE_POS.z);
    acceptGroup.add(box);
    const lab = makeLabel('clip_summary 8 000 · 保头保尾', '#ffd166', 1.5);
    lab.position.set(CORE_POS.x + 45, CORE_POS.y + 3.4, CORE_POS.z);
    acceptGroup.add(lab);
  })();
  sumGroup.add(acceptGroup);

  const rejectGroup = new THREE.Group();
  (function () {
    for (let i = 0; i < 9; i++) {
      const line = new THREE.Mesh(new THREE.BoxGeometry(4.2, 0.16, 0.5),
        new THREE.MeshBasicMaterial({ color: i === 4 ? HEX.core : 0x7f9cd0, transparent: true, opacity: 0.85 }));
      line.position.set(CORE_POS.x + 45, CORE_POS.y + 1.2 - i * 0.34, CORE_POS.z);
      rejectGroup.add(line);
    }
    const lab = makeLabel('机械账本 · merge 120 行保头保尾', '#9fe6ff', 1.5);
    lab.position.set(CORE_POS.x + 45, CORE_POS.y + 3.4, CORE_POS.z);
    rejectGroup.add(lab);
  })();
  sumGroup.add(rejectGroup);
  rejectGroup.visible = false;

  // 从被压区域到核心的光束
  const feedLine = (function () {
    const g = new THREE.BufferGeometry().setFromPoints([
      new THREE.Vector3(0, 2.5, TAPE_Z), CORE_POS.clone(),
    ]);
    const l = new THREE.Line(g, new THREE.LineBasicMaterial({
      color: 0xff9e6b, transparent: true, opacity: 0.35, blending: THREE.AdditiveBlending, depthWrite: false,
    }));
    sumGroup.add(l);
    return l;
  })();

  function setGateStates(states) {
    gates.forEach((g, i) => {
      const st = states[i] || 'skip';
      const c = st === 'ok' ? HEX.green : st === 'bad' ? HEX.pink : 0x44608f;
      g.material.color.setHex(c);
      g.material.opacity = st === 'skip' ? 0.5 : 0.95;
    });
  }

  // ═════════════════════════════ ④ 落地与取回 ═════════════════════════════

  // history 表（原文还在）—— 一个位于带子下方的「地窖」
  const vault = new THREE.Group();
  vault.position.set(0, -17, TAPE_Z);
  scene.add(vault);
  vault.add(new THREE.Mesh(
    new THREE.CylinderGeometry(11, 11, 8.5, 28, 5, true),
    new THREE.MeshBasicMaterial({ color: 0x2f5f9f, wireframe: true, transparent: true, opacity: 0.14 })
  ));
  const vaultGlow = new THREE.Sprite(new THREE.SpriteMaterial({
    map: glowTex(), color: 0x3f7fcf, transparent: true, opacity: 0.30,
    blending: THREE.AdditiveBlending, depthWrite: false,
  }));
  vaultGlow.scale.set(26, 12, 1);
  vault.add(vaultGlow);
  const vaultLabel = makeLabel('history 表 · 原文还在（只读）', '#8fa4c8', 1.7);
  vaultLabel.position.set(0, 6.2, 0);
  vault.add(vaultLabel);
  vault.visible = false;

  const recallLine = (function () {
    const g = new THREE.BufferGeometry().setFromPoints([
      new THREE.Vector3(0, -2, 0), new THREE.Vector3(0, 0, 0),
    ]);
    const l = new THREE.Line(g, new THREE.LineBasicMaterial({
      color: 0x9fe6ff, transparent: true, opacity: 0.7, blending: THREE.AdditiveBlending, depthWrite: false,
    }));
    l.visible = false;
    scene.add(l);
    return l;
  })();

  const returned = new THREE.Mesh(
    new THREE.BoxGeometry(1, 1, 1),
    new THREE.MeshBasicMaterial({ color: 0x9fe6ff, transparent: true, opacity: 0.95 })
  );
  returned.visible = false;
  scene.add(returned);

  // 重建布局：pinned → 摘要 → todo → tail → 保留窗（rebuild_context_messages）
  function rebuildTargets() {
    const cut = split.boundary;
    const older = HIST.slice(0, cut);
    const recent = HIST.slice(cut);
    const pinned = TAPE.slice(0, TAPE_HEAD_END); // system + skills + summary
    const todo = TAPE.filter((t) => t.cat === 'todo');
    const tails = TAPE.filter((t) => t.cat === 'tail');
    // 最后一条用户消息属于 compressible（recent 的尾巴），不在 tail_blocks 里
    // 重建顺序按 rebuild_context_messages：pinned（含摘要）→ todo → tail_blocks → recent
    const order = [].concat(pinned, todo, tails, recent, lastUserItem ? [lastUserItem] : []);
    let total = 0;
    for (const t of order) total += t.w + GAP;
    let x = -(total - GAP) / 2;
    const targets = new Map();
    for (const t of order) { targets.set(t, { x: x + t.w / 2, y: 0, z: 0 }); x += t.w + GAP; }
    // 被压的 older → 沉到地窖
    older.forEach((t, i) => {
      const a = (i / Math.max(1, older.length)) * 6.2832;
      const r = 4 + (i % 5) * 1.07;
      targets.set(t, { x: Math.cos(a) * r, y: -17 + (i % 3) * 0.9, z: Math.sin(a) * r });
    });
    return { targets, older, recent };
  }

  let lastUserItem = null;
  for (const t of TAPE) if (t.cat === 'user') lastUserItem = t;

  // 每帧把 slab 位置 lerp 到目标
  const slabTarget = new Map();
  function relaxSlabs(dt) {
    for (const t of TAPE) {
      const tgt = slabTarget.get(t) || t.home;
      t.mesh.position.x = lerp(t.mesh.position.x, tgt.x, 0.09);
      t.mesh.position.y = lerp(t.mesh.position.y, tgt.y, 0.09);
      t.mesh.position.z = lerp(t.mesh.position.z, tgt.z, 0.09);
    }
  }

  // ═════════════════════════════ 交互状态 ═════════════════════════════
  let lastRecalls = null;

  // ── 阶段 / 相机 / 可见性 ─────────────────────────────────────────────
  function applyStageVisuals() {
    tankGroup.visible = stage === 0;
    tankLabels.forEach((l) => { l.visible = stage === 0; });
    tapeGroup.visible = stage >= 1;
    splitMark.visible = (stage === 1 || stage === 2) && splitLive;
    anchorDots.forEach((d) => { if (stage < 1 || stage > 2) d.visible = false; });
    sumGroup.visible = stage === 2;
    vault.visible = stage === 3;
    returned.visible = false;
    recallLine.visible = false;

    if (stage === 1 || stage === 2) {
      // 继续保着切分后的颜色（②/③ 共用）
      paintTape();
    }
    if (stage === 3) {
      // 重建：只有「压缩过一次」的语义
      const rb = rebuildTargets();
      slabTarget.clear();
      rb.targets.forEach((v, k) => slabTarget.set(k, v));
      // 摘要块高亮
      for (const t of TAPE) t.mesh.material.opacity = t.cat === 'summary' ? 1 : 0.85;
    } else if (stage <= 2) {
      slabTarget.clear();
      TAPE.forEach((t) => slabTarget.set(t, t.home));
    }
    if (stage === 2) { setGateStates(gateStates); }
  }

  let gateStates = ['skip', 'skip', 'skip', 'skip', 'skip', 'skip'];

  function setGoalForStage(idx) {
    const g = STAGE_CAM[idx];
    goal.r = g.r; goal.phi = g.phi; goal.theta = g.theta;
    goal.tx = g.tx; goal.ty = g.ty; goal.tz = g.tz;
  }

  function setStage(idx) {
    stage = idx;
    document.body.dataset.stage = String(idx);
    document.querySelectorAll('#stages button[data-stage]').forEach((b) => {
      b.classList.toggle('on', Number(b.dataset.stage) === idx);
    });
    setGoalForStage(idx);
    if (idx >= 1) { if (!splitLive) updateSplit(toolLastTok); }
    applyStageVisuals();
    renderPanel();
  }

  // ───────────────────────────── 拖拽 / 缩放 / 悬停 ─────────────────────────────
  let dragging = false, lastX = 0, lastY = 0;
  const pointer = { x: 0, y: 0, sx: 0, sy: 0, on: false };
  canvas.addEventListener('pointerdown', (e) => {
    dragging = true; lastX = e.clientX; lastY = e.clientY;
    canvas.setPointerCapture(e.pointerId);
  });
  canvas.addEventListener('pointerup', (e) => {
    dragging = false;
    try { canvas.releasePointerCapture(e.pointerId); } catch (_) {}
  });
  canvas.addEventListener('pointermove', (e) => {
    if (dragging) {
      const dx = e.clientX - lastX, dy = e.clientY - lastY;
      lastX = e.clientX; lastY = e.clientY;
      goal.theta -= dx * 0.006;
      goal.phi = clamp(goal.phi - dy * 0.005, 0.12, Math.PI - 0.12);
    }
    pointer.x = (e.clientX / window.innerWidth) * 2 - 1;
    pointer.y = -(e.clientY / window.innerHeight) * 2 + 1;
    pointer.sx = e.clientX; pointer.sy = e.clientY;
    pointer.on = true;
  });
  canvas.addEventListener('pointerleave', () => { pointer.on = false; hideTip(); });
  canvas.addEventListener('wheel', (e) => {
    e.preventDefault();
    goal.r = clamp(goal.r * (1 + Math.sign(e.deltaY) * 0.08), 16, 260);
  }, { passive: false });

  const ray = new THREE.Raycaster();
  const tip = $('#tip');
  let tipKey = '';
  function hideTip() { tip.style.display = 'none'; tipKey = ''; }

  function updateTip() {
    if (!pointer.on || dragging || stage < 1) return hideTip();
    ray.setFromCamera(new THREE.Vector2(pointer.x, pointer.y), camera);
    let html = '', key = '';
    const hits = ray.intersectObjects(slabs, false);
    if (hits.length) {
      const t = hits[0].object.userData.slab;
      key = 'slab' + t.idx;
      const state = t.cat === 'history'
        ? (splitLive ? (HIST.indexOf(t) < split.boundary ? 'older（将被压）' : '保留窗（verbatim）') : '可压缩历史')
        : CAT_LABEL[t.cat] || t.cat;
      html = '<div class="k">#' + t.idx + ' · ' + esc(t.cat) + ' · ~' + fmt(t.base) + ' tok</div>'
        + '<div class="t">' + esc(t.label) + '</div>'
        + '<div class="m">' + esc(state) + '</div>';
    } else if (stage === 2) {
      const hs = ray.intersectObjects(sectionBeads, false);
      if (hs.length) {
        key = 'bead' + hs[0].object.userData.tipHtml;
        html = hs[0].object.userData.tipHtml;
      }
    }
    if (!html) return hideTip();
    if (key !== tipKey) { tipKey = key; tip.innerHTML = html; }
    tip.style.display = 'block';
    tip.style.left = Math.min(pointer.sx + 16, window.innerWidth - 340) + 'px';
    tip.style.top = Math.min(pointer.sy + 14, window.innerHeight - 110) + 'px';
  }

  // ───────────────────────────── ③ 的摘要示例 + 闸门复算 ─────────────────────────────

  const DEMO = {
    transcript: [
      '[user] 把 src-tauri/src/retry.rs 的退避改成带抖动的指数退避，上限 30 秒',
      '[assistant] 读了 src-tauri/src/retry.rs：RetryPolicy::delay(attempt) 现在是 2^n 秒，没有抖动。',
      '[tool] run_shell(cargo test --lib retry) → 3 passed; 1 failed: retry_caps_at_max_delay',
      '[assistant] 在 RetryPolicy::delay 里加了 jitter：delay = min(30s, 2^n) * (0.5..1.0)。retry_caps_at_max_delay 这条用例还没修，pending。',
      '[user] 上限改成 20 秒',
      '[assistant] 把 RETRY_MAX_DELAY_SECS 改成 20，还没重跑测试（未完成）。',
    ].join('\n'),
  };

  const SUM_OK =
    '1. Completed Work: 改了 `src-tauri/src/retry.rs` 的 `RetryPolicy::delay`（加 jitter）；`RETRY_MAX_DELAY_SECS` 改成 20。`cargo test --lib retry` 仍 1 failed。\n' +
    '2. Decisions and Reasons: 抖动取 0.5–1.0 倍；上限从 30 秒收到 20 秒（用户要求）。\n' +
    '3. Files and Identifiers: `src-tauri/src/retry.rs` · `RetryPolicy::delay` · `RETRY_MAX_DELAY_SECS` · `retry_caps_at_max_delay`\n' +
    '4. Errors and Fixes: 还没修 `retry_caps_at_max_delay`（仍失败）。\n' +
    '5. User Messages: 「退避加抖动，上限 30 秒」→ 后改成「上限改成 20 秒」。\n' +
    '6. Pending and Next Step: 修 `retry_caps_at_max_delay`；重跑 `cargo test --lib retry`。\n' +
    '7. Live State: 改了 `RETRY_MAX_DELAY_SECS` 但还没跑测试 —— 未完成。';

  const SUM_INVENTED = SUM_OK
    .replace('`src-tauri/src/retry.rs` · ', '')
    .replace('3. Files and Identifiers: ',
      '3. Files and Identifiers: `src-tauri/src/billing/charge.rs` · `RetryJitterClock` · `retry_backoff_floor` · ');

  const SUM_RESOLVED_ALL =
    '1. Completed Work: 改了 `src-tauri/src/retry.rs` 的 `RetryPolicy::delay`，加了 jitter；`RETRY_MAX_DELAY_SECS` 改成 20。\n' +
    '2. Decisions and Reasons: 抖动 0.5–1.0 倍，上限 20 秒。\n' +
    '3. Files and Identifiers: `src-tauri/src/retry.rs` · `RetryPolicy::delay` · `RETRY_MAX_DELAY_SECS` · `retry_caps_at_max_delay`\n' +
    '4. Errors and Fixes: 修好了 `retry_caps_at_max_delay`。\n' +
    '5. User Messages: 退避加抖动；上限改成 20 秒。\n' +
    '6. Wrap-up: 全部完成，测试全绿。\n' +
    '7. Result: `cargo test --lib retry` 4 passed。';

  const SUM_DROPPED =
    '1. Completed Work: 改了 `src-tauri/src/retry.rs` 的 `RetryPolicy::delay`（加 jitter）；`RETRY_MAX_DELAY_SECS` 改成 20。\n' +
    '2. Files and Identifiers: `src-tauri/src/retry.rs` · `RetryPolicy::delay` · `RETRY_MAX_DELAY_SECS` · `retry_caps_at_max_delay`\n' +
    '3. Errors and Fixes: 还没修 `retry_caps_at_max_delay`。\n' +
    '4. User Messages: 退避加抖动；上限改成 20 秒。\n' +
    '5. Pending and Next Step: 修 `retry_caps_at_max_delay`，重跑 `cargo test --lib retry`。\n' +
    '6. Live State: 改了 `RETRY_MAX_DELAY_SECS` 但还没跑测试 —— 未完成。\n' +
    '7. Notes: 数字与标识符保持原文。';

  const SCEN = [
    { id: 'ok', label: '合格摘要', finish: 'stop', text: SUM_OK, prev: null },
    { id: 'invented', label: '编造了 3 个标识符', finish: 'stop', text: SUM_INVENTED, prev: null },
    { id: 'unresolved', label: '未决项被写成已完成', finish: 'stop', text: SUM_RESOLVED_ALL, prev: null },
    { id: 'dropped', label: '增量里丢了稳定段', finish: 'stop', text: SUM_DROPPED, prev: SUM_OK },
    { id: 'length', label: '输出被截断（length）', finish: 'length', text: SUM_OK, prev: null },
  ];

  // accept_summary 的逐条复刻（顺序与 Rust 一致）
  function summarySectionCount(text) {
    const numbered = text.split(/\r?\n/).filter((line) => {
      const trimmed = line.replace(/^[#*\->\s]+/, '');
      return /^[1-9][.)、:．]/.test(trimmed);
    }).length;
    const titled = (S.sections || []).filter((t) => text.includes(t)).length;
    return Math.max(numbered, titled);
  }
  function mentionsUnresolved(text) {
    const lower = String(text).toLowerCase();
    return (S.unresolved || []).some((m) => lower.includes(m));
  }
  function looksLikeLiteral(token) {
    if (Array.from(token).length < 4) return false;
    if (token.includes('_') && /[A-Za-z]/.test(token)) return true;
    const dot = token.lastIndexOf('.');
    if (dot > 0) {
      const stem = token.slice(0, dot), ext = token.slice(dot + 1);
      if (stem.length > 0 && ext.length >= 2 && ext.length <= 4 &&
        /^[A-Za-z]/.test(ext) && /^[A-Za-z0-9]+$/.test(ext)) return true;
    }
    if (token.includes('/')) {
      return token.split('/').filter((s) => Array.from(s).length >= 3).length >= 2;
    }
    return false;
  }
  function summaryIdentifiers(summary) {
    const out = [];
    String(summary).split('`').forEach((part, index) => {
      const inside = index % 2 === 1;
      const tokens = part.split(/[^\p{L}\p{N}_.\-\/]/u);
      for (const token of tokens) {
        if (Array.from(token).length < 3 || /^[0-9]+$/.test(token)) continue;
        if (inside || looksLikeLiteral(token)) out.push(token);
      }
    });
    return out;
  }
  function identifierGrounded(candidate, haystack) {
    const lower = candidate.toLowerCase();
    if (haystack.includes(lower)) return true;
    const stem = lower.split(/[(),:#?!。]/).find((p) => Array.from(p).length >= 3);
    if (stem && haystack.includes(stem)) return true;
    const parts = lower.split(/[:/\\\.]/).filter((p) => Array.from(p).length >= 3);
    return parts.length > 1 && parts.every((p) => haystack.includes(p));
  }
  function ungroundedIdentifiers(summary, transcript) {
    const hay = String(transcript).toLowerCase();
    const seen = new Set(); const missing = [];
    for (const c of summaryIdentifiers(summary)) {
      const k = c.toLowerCase();
      if (seen.has(k)) continue;
      seen.add(k);
      if (!identifierGrounded(c, hay)) missing.push(c);
    }
    return missing;
  }

  // 返回 { pass, gate: [6 个状态], verdict, reason, ungrounded }
  function runGate(scen) {
    const g = ['skip', 'skip', 'skip', 'skip', 'skip', 'skip'];
    const text = String(scen.text).trim();
    // 1 finish_reason
    if (scen.finish === 'cancelled') { g[0] = 'bad'; return { pass: false, gate: g, reason: 'cancelled' }; }
    if (scen.finish === 'length') { g[0] = 'bad'; return { pass: false, gate: g, reason: 'truncated by the output cap' }; }
    g[0] = 'ok';
    // 2 长度
    if (Array.from(text).length < (C.CONTEXT_SUMMARY_MIN_CHARS || 80)) {
      g[1] = 'bad'; return { pass: false, gate: g, reason: 'degenerate answer' };
    }
    g[1] = 'ok';
    // 3 段数
    if (summarySectionCount(text) < (C.CONTEXT_SUMMARY_MIN_SECTIONS || 5)) {
      g[2] = 'bad'; return { pass: false, gate: g, reason: 'missing sections' };
    }
    g[2] = 'ok';
    // 4 未决项
    if (mentionsUnresolved(DEMO.transcript) && !mentionsUnresolved(text)) {
      g[3] = 'bad'; return { pass: false, gate: g, reason: 'unresolved work lost' };
    }
    g[3] = 'ok';
    // 5 稳定段
    if (scen.prev) {
      for (const title of (S.stable || [])) {
        if (scen.prev.includes(title) && !text.includes(title)) {
          g[4] = 'bad';
          return { pass: false, gate: g, reason: 'stable section dropped: ' + title };
        }
      }
    }
    g[4] = scen.prev ? 'ok' : 'skip';
    // 6 标识符落地
    const missing = ungroundedIdentifiers(text, DEMO.transcript);
    if (missing.length > (C.CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS == null ? 2 : C.CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS)) {
      g[5] = 'bad';
      return { pass: false, gate: g, reason: 'identifiers not in the transcript: ' + missing.join(', '), ungrounded: missing };
    }
    g[5] = 'ok';
    return { pass: true, gate: g, reason: '', ungrounded: missing };
  }

  // ───────────────────────────── ④ 的召回示例（history_recall grep / read） ─────────────────────────────

  const ARCHIVE = [
    { id: 102, role: 'user', ts: '2026-12-18 09:12:04', text: '把 src-tauri/src/retry.rs 的退避改成带抖动的指数退避，上限 30 秒' },
    { id: 103, role: 'assistant', ts: '2026-12-18 09:12:11', text: '读了 src-tauri/src/retry.rs：RetryPolicy::delay(attempt) 现在是 2^n 秒，没有抖动。' },
    { id: 104, role: 'tool', ts: '2026-12-18 09:13:26', text: 'run_shell(cargo test --lib retry) → 3 passed; 1 failed: retry_caps_at_max_delay' },
    { id: 105, role: 'assistant', ts: '2026-12-18 09:13:40', text: '在 RetryPolicy::delay 里加了 jitter：delay = min(30s, 2^n) * (0.5..1.0)。retry_caps_at_max_delay 这条用例还没修，pending。' },
    { id: 106, role: 'user', ts: '2026-12-18 09:15:02', text: '上限改成 20 秒' },
    { id: 107, role: 'assistant', ts: '2026-12-18 09:15:20', text: '把 RETRY_MAX_DELAY_SECS 改成 20，还没重跑测试（未完成）。' },
  ];

  function runGrep(query) {
    const q = String(query || '').trim();
    if (!q) return { query: '', matches: [] };
    let re = null;
    try { re = new RegExp(q, 'i'); } catch (_) { re = null; }
    const matches = [];
    for (const m of ARCHIVE) {
      const hit = re ? re.test(m.text) : m.text.toLowerCase().includes(q.toLowerCase());
      if (!hit) continue;
      // 截一段上下文
      let snippet = m.text;
      if (re) {
        const mm = re.exec(m.text);
        if (mm) {
          const a = Math.max(0, mm.index - 26), b = Math.min(m.text.length, mm.index + mm[0].length + 34);
          snippet = (a > 0 ? '…' : '') + m.text.slice(a, b) + (b < m.text.length ? '…' : '');
        }
      }
      matches.push({ id: m.id, role: m.role, ts: m.ts, snippet, text: m.text });
    }
    return { query: q, matches };
  }

  // ───────────────────────────── 面板文字 / 渲染 ─────────────────────────────

  const panel = $('#panel');

  function stat(v, label, sub) {
    return '<div class="stat"><b>' + esc(v) + '</b><span>' + label + '</span>' +
      (sub ? '<i>' + sub + '</i>' : '') + '</div>';
  }
  function flow(steps) {
    return '<div class="flow">' + steps.map((s, i) =>
      (i ? '<div class="arrow"></div>' : '') +
      '<div class="node"><div class="num">' + (i + 1) + '</div><div class="body">' + s + '</div></div>').join('') + '</div>';
  }
  function barsFrom(rows, colorOf, labelOf, valOf) {
    const max = Math.max.apply(null, rows.map((r) => r.v || 0)) || 1;
    return rows.map((r) => {
      const c = colorOf ? colorOf(r) : 'var(--core)';
      return '<div class="bar" style="color:' + c + '">' +
        '<span class="lbl" style="color:var(--dim)">' + esc(labelOf ? labelOf(r) : r.k) + '</span>' +
        '<span class="track"><span class="fill" style="width:' + Math.max(2, (r.v / max) * 100).toFixed(1) + '%"></span></span>' +
        '<span class="val">' + (valOf ? valOf(r) : r.v) + '</span></div>';
    }).join('');
  }

  // ───── ① 触发 ─────
  function panelStage0() {
    const tr = triggerOf(usageTarget);
    return '' +
      '<h2>① 触发 · 什么时候压</h2>' +
      '<div class="lead">压缩不是定时器，是<em>水位</em>：每次请求前估算 token 用量、对话结束后看真实用量，' +
      '撞到阈值才走。四条路径、两套阈值，每轮封顶 ' + (C.CONTEXT_MAX_COMPRESSIONS_PER_TURN || 2) + ' 次。</div>' +
      '<div class="stats">' +
      stat(pct2(W.hit || 0), '近 ' + (W.days || 14) + ' 天 prompt 缓存命中', fmt(W.rounds) + ' 轮 · ' + (W.sessions || 0) + ' 会话') +
      stat(fmt(Math.round((W.avgPrompt || 0) / 1000)) + 'k', '平均一次请求的 prompt（token）', 'p50 ' + fmt(Math.round((W.p50 || 0) / 1000)) + 'k · p90 ' + fmt(Math.round((W.p90 || 0) / 1000)) + 'k') +
      stat(W.compressedRounds + '', '真的压过（重填）的轮数', W.compressedSessions + ' 个会话 · 占 ' + (W.rounds ? (W.compressedRounds / W.rounds * 100).toFixed(2) : '0') + '%') +
      '</div>' +
      '<div class="card"><h3>调一调水位 <span class="hint">占窗口的百分比</span></h3>' +
      '<input id="usg" type="range" min="20" max="110" step="1" value="' + Math.round(usageTarget * 100) + '" />' +
      '<div class="rngread"><span>20%</span><span id="usgVal">' + Math.round(usageTarget * 100) + '%</span><span>110%（溢出）</span></div>' +
      '<div id="usgOut" style="margin-top:8px">' + usgLine(tr) + '</div>' +
      '</div>' +
      '<div class="card"><h3>四条路径（按源码常量）</h3>' +
      flow([
        '<b>预测式预检</b>：请求前估算 ≥ <code>' + (C.CONTEXT_PRECHECK_RATIO || 0.9) + '</code> × 窗口 → 先压再发（<code>CONTEXT_PRECHECK_RATIO</code>）',
        '<b>响应后压缩</b>：本轮真实用量 ≥ <code>' + (C.CONTEXT_COMPRESSION_THRESHOLD || 0.8) + '</code> × 窗口 → 下一轮前压（<code>CONTEXT_COMPRESSION_THRESHOLD</code>）',
        '<b>溢出 → 反应式恢复</b>：provider 报 context overflow → 保留窗降到 <code>' + (C.CONTEXT_REACTIVE_KEEP_RECENT_MESSAGES || 6) + '</code> 条，只重试一次',
        '<b>换模型</b>（<code>compress_for_switch</code>）：还要求 ≥ <code>' + (C.CONTEXT_SWITCH_MIN_NEW_MESSAGES || 2) + '</code> 条新前端消息——旧 transcript 大多已在摘要里',
        '每轮最多 <code>' + (C.CONTEXT_MAX_COMPRESSIONS_PER_TURN || 2) + '</code> 次 pass；静态负载占满 → 饱和停（<code>CONTEXT_MAX_COMPRESSIONS_PER_TURN</code>）',
      ]) +
      '</div>' +
      '<div class="card"><h3>prompt 有多大（近 ' + (W.days || 14) + ' 天 · ' + fmt(W.rounds) + ' 轮）</h3><div class="bars">' +
      barsFrom((S.bands || []).map((b) => ({ k: b.label, v: b.rounds })),
        (r) => (r.k === '100–200k' ? 'var(--core)' : 'var(--blue)'),
        (r) => r.k + ' tok', (r) => fmt(r.v)) +
      '</div><div class="note">p50 <b>' + fmt(W.p50) + '</b> · p90 <b>' + fmt(W.p90) + '</b> · max <b>' + fmt(W.max) + '</b> token。' +
      '平均每次请求 <b>' + fmt(W.avgPrompt) + '</b> token，其中未命中缓存 <b>' + fmt(W.avgUncached) + '</b>。</div></div>' +
      '<div class="card"><h3>缓存代价 · 未命中是谁（同窗口实测）</h3><div class="bars">' +
      barsFrom((S.buckets || []).map((b) => ({ k: b.kind, v: b.uncached, pp: b.pp, share: b.share })),
        (r) => (r.k === 'truncated' ? 'var(--gold)' : r.k === 'append' ? 'var(--core)' : 'var(--blue)'),
        (r) => r.k, (r) => '+' + r.pp.toFixed(3) + 'pp') +
      '</div><div class="note">命中率 = 1 − 未命中 / prompt = <b>' + pct2(W.hit || 0) + '</b>。' +
      '大头是 <b>append</b>（' + ((((S.buckets || [])[0] || {}).share || 0) * 100).toFixed(1) + '%）——每轮尾部追加，压缩救不了；' +
      '<b>truncated</b>（压完重填）只占 <b>' + ((((S.buckets || []).find((b) => b.kind === 'truncated') || {}).share || 0) * 100).toFixed(1) + '%</b>（' +
      (((S.buckets || []).find((b) => b.kind === 'truncated') || {}).pp || 0).toFixed(3) + 'pp）。</div></div>';
  }
  function usgLine(tr) {
    const u = Math.round(usageTarget * 100);
    const color = tr.key === 'idle' ? 'var(--dim)' : tr.key === 'post' ? 'var(--gold)' : 'var(--pink)';
    return '<div style="font-size:12px;line-height:1.6"><b style="color:' + color + '">' + esc(tr.name) + '</b>' +
      '<div class="note" style="margin-top:3px">' + esc(tr.detail) + '</div></div>';
  }

  // ───── ② 切分 ─────
  function panelStage1() {
    const s = split;
    const olderN = s.boundary, keptN = HIST.length - s.boundary;
    return '' +
      '<h2>② 切分 · 谁留下、谁被压</h2>' +
      '<div class="lead">进 <code>compress_prepare</code> 的是一张有序的 prompt：<em>静态头永远留下</em>，' +
      '<em>动态块排在尾</em>，中间是可压缩历史。被压的是 older，保留窗是 recent（逐字不动）。</div>' +
      '<div class="card"><h3>调一调「最近一条工具输出」 <span class="hint">deeper_keep_recent</span></h3>' +
      '<input id="tls" type="range" min="1500" max="60000" step="500" value="' + toolLastTok + '" />' +
      '<div class="rngread"><span>1.5k token</span><span id="tlsVal">' + fmt(toolLastTok) + ' tok</span><span>60k token</span></div>' +
      '<div id="splitOut" style="margin-top:8px">' + splitOut(s) + '</div>' +
      '</div>' +
      '<div class="card"><h3>六个桶（现在的切分）</h3><dl class="kv">' +
      '<dt>pinned</dt><dd>' + TAPE_HEAD_END + ' 条（system ' + TAPE.filter((t) => t.cat === 'system').length + ' + skills ' + TAPE.filter((t) => t.cat === 'skills').length +
      ' + 摘要 ' + TAPE.filter((t) => t.cat === 'summary').length + '）——永远原样</dd>' +
      '<dt>older</dt><dd><b>' + olderN + '</b> 条 → 进 transcript，被摘要替代（橙）</dd>' +
      '<dt>recent</dt><dd><b>' + keptN + '</b> 条 → 原样保留（绿）</dd>' +
      '<dt>todo / tail</dt><dd>todo 1 条 + 每轮脚手架 2 条（mission / 本 turn）——动态块，从不进摘要</dd>' +
      '<dt>last user</dt><dd>1 条（本轮指令）——永不被压掉</dd>' +
      '</dl><div class="note">没有 LLM 时的机械兜底也只压 older；<b>保留窗为空</b>（recent 空）或 older 少于 ' +
      '<b>' + (C.CONTEXT_MIN_COMPRESS_MESSAGES || 4) + '</b> 条 → 不值得，<code>compress_prepare</code> 返回 None，prompt 原样。</div></div>' +
      '<div class="card"><h3>保留窗怎么算的</h3><div class="note" style="margin-top:0">' +
      '<code>budget = max(' + (C.CONTEXT_KEEP_MIN_TOKENS || 6000) + ', (总 token − 静态头) / ' + (C.CONTEXT_KEEP_SHRINK_DIVISOR || 3) + ')</code><br>' +
      '从整张 list 的尾巴往前数，装进 budget 的条数（<b>上限 ' + (C.CONTEXT_KEEP_RECENT_MESSAGES || 12) +
      ' 条、最少 2 条</b>）就是 <code>keep_recent</code>；这个数随后应用到 <b>可压缩历史</b>的尾部。<br>' +
      '再对齐<em>干净轮次边界</em>（<code>is_clean_split_boundary</code>）：落在 tool/tool_calls 中间就往前/往后挪，' +
      '别把 tool_call 和它的 tool 结果切开；挪到最头仍然不干净 → recent 全留、不值得。</div>' +
      '<div class="note">边界锚点（<code>CONTEXT_BOUNDARY_ANCHORS</code> = ' + (C.CONTEXT_BOUNDARY_ANCHORS || 3) +
      '）＝ older 最后 3 条的前缀，压进 <code>boundary_text</code> 随摘要落库，下一轮校验摘要是否过期（金点标记）。</div></div>' +
      '<div class="card tight"><h3>被拒 = 一个字节都不动</h3><div class="note">' +
      '旧版压缩失败也会 rebuild prompt（把 todo 与每轮脚手架挪到保留窗前 → 整段冷重填）。现在 <code>compress_prepare</code> 只读，' +
      '拒绝的 pass 不改 <code>all_messages</code>——这就是 T0-3 的修复。</div></div>';
  }
  function splitOut(s) {
    return '<div style="font-size:12px;line-height:1.6">' +
      '<b style="color:var(--core)">总量 ' + fmt(s.total) + ' token → budget ' + fmt(s.budget) + ' → keep ' + s.keep + ' 条</b>' +
      '<div class="note" style="margin-top:3px">切点：历史第 ' + s.boundary + ' / ' + HIST.length + ' 条；' +
      'older <b>' + s.boundary + '</b> 条被压，recent <b>' + (HIST.length - s.boundary) + '</b> 条保留。</div></div>';
  }

  // ───── ③ 摘要与验收 ─────
  let scenIdx = 0;
  function panelStage2() {
    const sc = SCEN[scenIdx];
    const res = runGate(sc);
    return '' +
      '<h2>③ 摘要与验收 · 七段 + 六道闸门</h2>' +
      '<div class="lead">摘要是一次<em>独立的纯文本请求</em>（不许调工具）：<code>cap_transcript</code> 把 older 截到 ' +
      '<b>' + (C.CONTEXT_SUMMARY_INPUT_CHARS || 96000) + '</b> 字符（保头保尾，1/5 给开头）→ 七段提示词。' +
      '回答要过六道确定性闸门，任一不过就掉到<em>机械行账本</em>兜底。</div>' +
      '<div class="card"><h3>七个段（SUMMARY_SECTION_TITLES）</h3>' +
      '<div class="chiprow" style="margin-top:2px">' + (S.sections || []).map((t, i) =>
        '<span class="chip" style="cursor:default">' + (i + 1) + ' · ' + esc(t) + '</span>').join('') + '</div>' +
      '<div class="note">提示词还有两条硬规则：不得引入 transcript 里没有的路径/名字/结论；未决的事必须留在第 6 段' +
      '（<code>Pending and Next Step</code>）。上一版摘要以「incremental UPDATE, not a rewrite」喂回去——' +
      '稳定段（1-4）原样保留，只重写 6-7。</div></div>' +
      '<div class="card"><h3>摘要请求的尺寸（常量）</h3><dl class="kv">' +
      '<dt>输入</dt><dd>older 的 transcript ≤ <b>' + (C.CONTEXT_SUMMARY_INPUT_CHARS || 96000) + '</b> 字符（<code>cap_transcript</code>：头 1/5 + 尾，中间省略）</dd>' +
      '<dt>输出</dt><dd>通过 <code>accept_summary</code> 后 <code>clip_summary</code> 到 <b>' + (C.CONTEXT_SUMMARY_MAX_CHARS || 8000) + '</b> 字符（保头保尾：3/5 头 + 尾）</dd>' +
      '<dt>门槛</dt><dd>≥ <b>' + (C.CONTEXT_SUMMARY_MIN_CHARS || 80) + '</b> 字符 · ≥ <b>' + (C.CONTEXT_SUMMARY_MIN_SECTIONS || 5) + '</b> 段 · 编造标识符 ≤ <b>' + (C.CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS == null ? 2 : C.CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS) + '</b></dd>' +
      '</dl></div>' +
      '<div class="card"><h3>试一个摘要 <span class="hint">点场景 → 六道闸门</span></h3>' +
      '<div class="chiprow" id="scRow">' + SCEN.map((s, i) =>
        '<button class="chip' + (i === scenIdx ? ' on' : '') + (s.id === 'ok' ? '' : ' bad') + '" data-scen="' + i + '">' + esc(s.label) + '</button>').join('') +
      '</div>' +
      '<div id="gateOut">' + gateOut(res, sc) + '</div>' +
      '</div>' +
      '<div class="card tight"><h3>掉下来时的机械账本</h3><div class="note">' +
      '<code>summarize_older_mechanically</code>：一条消息一行，tool 轮压成 <code>- tool name(args) → 结果预览</code>；' +
      '行数封顶 <b>' + (C.CONTEXT_SUMMARY_MAX_LINES || 120) + '</b> 行，合并时<em>保头保尾</em>（前面插 <code>[… N lines omitted …]</code>）——' +
      '头和尾都是「没有第二条会重复」的条目。单条上限 ' + (C.CONTEXT_LEDGER_MSG_CHARS || 2000) + ' 字符 · 工具参数 ' +
      (C.CONTEXT_LEDGER_ARG_CHARS || 120) + ' · 结果 ' + (C.CONTEXT_LEDGER_RESULT_CHARS || 200) + '。</div></div>';
  }
  function gateOut(res, sc) {
    const checks = [
      ['1', 'finish_reason 不是 cancelled / length', 'length 截断 = 尾巴丢了（待办/下一步）'],
      ['2', '字符数 ≥ ' + (C.CONTEXT_SUMMARY_MIN_CHARS || 80), ''],
      ['3', '段数 ≥ ' + (C.CONTEXT_SUMMARY_MIN_SECTIONS || 5), '编号或标题计数取大'],
      ['4', '未决项没丢', 'transcript 有未决 → 摘要也得有「未决/下一步」'],
      ['5', '稳定段没丢', (sc.prev ? '上一版有 ' + (S.stable || []).join(' / ') : '首次摘要 → skip')],
      ['6', '编造标识符 ≤ ' + (C.CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS == null ? 2 : C.CONTEXT_SUMMARY_MAX_UNGROUNDED_IDENTIFIERS), '反引号 / snake_case / 文件名 / 多段路径'],
    ];
    const rows = checks.map((c, i) => {
      const st = res.gate[i];
      const ic = st === 'ok' ? '✓' : st === 'bad' ? '✗' : '·';
      return '<div class="gate ' + (st === 'ok' ? 'ok' : st === 'bad' ? 'bad' : 'skip') + '">' +
        '<span class="ic">' + ic + '</span><span class="g-body">' + c[0] + '. ' + esc(c[1]) +
        (c[2] ? '<div class="g-why">' + esc(c[2]) + '</div>' : '') + '</span></div>';
    }).join('');
    const verdict = res.pass
      ? '<div class="verdict ok"><b>通过 → clip_summary(' + (C.CONTEXT_SUMMARY_MAX_CHARS || 8000) + ')</b>' +
        '：这条摘要会替换 older 区，长度按 3/5 头 + 尾截断。</div>'
      : '<div class="verdict bad"><b>拒收：' + esc(res.reason) + '</b>' +
        '<div style="margin-top:3px">→ 这一 pass 掉到 <code>summarize_older_mechanically</code>（机械行账本），不丢事实。</div></div>';
    const shown = sc.text.length > 640 ? sc.text.slice(0, 600) + '\n…' : sc.text;
    return '<div>' + rows + '</div>' + verdict +
      '<pre style="margin-top:9px">' + esc(shown) + '</pre>' +
      '<div class="note">示例 transcript（DEMO）：<br>' + esc(DEMO.transcript).replace(/\n/g, '<br>') + '</div>';
  }

  // ───── ④ 落地与取回 ─────
  let grepQuery = 'retry.rs';
  function panelStage3() {
    const sm = S.summaries || {};
    const rc = S.recall || {};
    const r = runGrep(grepQuery);
    return '' +
      '<h2>④ 落地与取回 · 新 prompt、覆盖点、与取回的原文</h2>' +
      '<div class="lead">摘要作为<em>一条 user 消息</em>（四条 framing 行）插回 pinned 之后；' +
      '被它替代的消息继续躺在 <code>history</code> 表里，由只读工具 <code>history_recall</code> 读回。</div>' +
      '<div class="card"><h3>重建后的顺序（rebuild_context_messages）</h3>' +
      flow([
        '<b>pinned</b>：system prompt + 技能/规则块（原样）',
        '<b>摘要消息</b>：<code>INTERNAL CONTEXT - SESSION SUMMARY</code> + 续写前缀 + 归档指针 + 召回指针 + 七段正文',
        '<b>todo 块</b>（purple）→ <b>每轮脚手架</b>（mission / 本 turn，pink）',
        '<b>保留窗</b>：recent K 条，逐字不动（绿）',
      ]) +
      '</div>' +
      '<div class="card"><h3>摘要消息的四行 framing</h3><pre>' +
      esc((S.markers && S.markers.CONTEXT_SUMMARY_MARKER) || 'INTERNAL CONTEXT - SESSION SUMMARY') + '\n' +
      '[This session is being continued from a previous conversation …]\n' +
      "[The compressed portion is also archived in this session's memory: scope `session`, keys starting `session-archive-`.]\n" +
      '[The messages this summary replaced are still stored verbatim for this session: call the `history_recall` tool …]' +
      '</pre><div class="note">四行都被 <code>extract_summary_body</code> 逐代剥回去——所以旧摘要行也能解析。</div></div>' +
      '<div class="card"><h3>覆盖点（session_summaries · 实测）</h3><dl class="kv">' +
      '<dt>covered_messages</dt><dd>摘要替代的前端消息数：合计 <b>' + (sm.coveredTotal || 0) + '</b> 条，' + (sm.coveredRows || 0) + ' 行</dd>' +
      '<dt>boundary_text</dt><dd>older 最后 ' + (C.CONTEXT_BOUNDARY_ANCHORS || 3) + ' 条的前缀——下一轮用它校验摘要有没有过期</dd>' +
      '<dt>摘要正文</dt><dd>最长 <b>' + fmt(sm.maxChars || 0) + '</b> 字符 · 平均 ' + fmt(sm.avgChars || 0) + ' 字符（上限 ' + (C.CONTEXT_SUMMARY_MAX_CHARS || 8000) + '）</dd>' +
      '<dt>库里</dt><dd>' + (sm.rows || 0) + ' 行（全库只发生过 ' + (sm.rows || 0) + ' 次压缩——压缩很稀有）· 最近 ' + esc(String(sm.last || '—')) + '</dd>' +
      '</dl></div>' +
      '<div class="card"><h3>取回：history_recall <span class="hint">grep → 点一条 → read</span></h3>' +
      '<div class="chiprow" id="gRow">' +
      ['retry.rs', 'cargo test', '30 秒', 'jitter'].map((q) =>
        '<button class="chip' + (grepQuery === q ? ' on' : '') + '" data-grep="' + esc(q) + '">' + esc(q) + '</button>').join('') +
      '</div>' +
      '<div id="grepOut">' + grepOut(r) + '</div>' +
      '<div class="note">每条语句都钉死 <code>session_id = ?1</code>（只能看本会话）；纯只读；返回 ' +
      '<b>' + (rc.MESSAGE_CHARS || 1500) + '</b> 字符/条 · 总 <b>' + (rc.OUTPUT_CHARS || 6000) +
      '</b> · ≤ <b>' + (rc.MAX_MATCHES || 20) + '</b> 条 · 区间 ≤ <b>' + (rc.MAX_RANGE || 40) +
      '</b> 条 —— 因为每个结果都会追加在本轮 prompt 的尾巴，是纯未缓存的输入。</div>' +
      '</div>' +
      '<div class="card tight"><h3>代价：三条数字</h3><div class="note" style="margin-top:0">' +
      '· 每次压缩还会往 <code>api_requests</code> 写一行自己（<code>prefix_break = "summary"</code>）——现已录 ' + (S.summaryRows || 0) + ' 行；<br>' +
      '· 新增 <code>history_recall</code> 工具 = 一次 <b>tools 断点</b>（工具表在所有块之前，改一次整段 prompt 冷重填）；<br>' +
      '· 每次 recall 调用 ~2k token 的 append —— 命中率按追加量线性扣，所以上限就是重点。</div></div>';
  }
  function grepOut(r) {
    if (!r.query) return '<div class="note" style="margin-top:4px">点一个查询，用 <code>grep</code> 在归档里搜。</div>';
    if (!r.matches.length) return '<div class="note" style="margin-top:4px">没有命中。</div>';
    const rows = r.matches.map((m) =>
      '<tr class="hit" data-id="' + m.id + '"><td class="n">#' + m.id + '</td><td>' + esc(m.role) + '</td><td>' +
      esc(m.snippet) + '</td></tr>').join('');
    return '<table class="rank" style="margin-top:8px"><thead><tr><th style="width:44px">id</th>' +
      '<th style="width:72px">role</th><th>匹配</th></tr></thead><tbody>' + rows + '</tbody></table>' +
      '<div id="readOut"></div>' +
      '<div class="note">点一行 = <code>read(id)</code>，返回原文（截到 ' + (S.recall && S.recall.MESSAGE_CHARS || 1500) + ' 字符）。</div>';
  }

  // ───────────────────────────── 面板渲染 & 事件绑定 ─────────────────────────────
  function renderPanel() {
    if (stage === 0) { panel.innerHTML = panelStage0(); wireStage0(); }
    else if (stage === 1) { panel.innerHTML = panelStage1(); wireStage1(); }
    else if (stage === 2) { panel.innerHTML = panelStage2(); wireStage2(); }
    else { panel.innerHTML = panelStage3(); wireStage3(); }
    panel.scrollTop = 0;
  }

  function wireStage0() {
    const el = $('#usg');
    if (!el) return;
    el.addEventListener('input', () => {
      tourStop();
      applyUsage(Number(el.value) / 100);
      const v = $('#usgVal'); if (v) v.textContent = el.value + '%';
      const o = $('#usgOut'); if (o) o.innerHTML = usgLine(triggerOf(usageTarget));
    });
  }

  function wireStage1() {
    const el = $('#tls');
    if (!el) return;
    el.addEventListener('input', () => {
      tourStop();
      toolLastTok = Number(el.value);
      const v = $('#tlsVal'); if (v) v.textContent = fmt(toolLastTok) + ' tok';
      updateSplit(toolLastTok);
      const o = $('#splitOut'); if (o) o.innerHTML = splitOut(split);
    });
  }

  function wireStage2() {
    const scRow = $('#scRow');
    if (scRow) {
      scRow.querySelectorAll('[data-scen]').forEach((b) => {
        b.addEventListener('click', () => {
          tourStop();
          scenIdx = Number(b.dataset.scen);
          const res = runGate(SCEN[scenIdx]);
          gateStates = res.gate;
          setGateStates(gateStates);
          acceptGroup.visible = res.pass;
          rejectGroup.visible = !res.pass;
          const out = $('#gateOut'); if (out) out.innerHTML = gateOut(res, SCEN[scenIdx]);
          scRow.querySelectorAll('.chip').forEach((c) =>
            c.classList.toggle('on', Number(c.dataset.scen) === scenIdx));
        });
      });
    }
    // 初始化：让与当前场景对应的出口可见
    const res0 = runGate(SCEN[scenIdx]);
    gateStates = res0.gate;
    setGateStates(gateStates);
    acceptGroup.visible = res0.pass;
    rejectGroup.visible = !res0.pass;
  }

  function wireStage3() {
    const gRow = $('#gRow');
    if (gRow) {
      gRow.querySelectorAll('[data-grep]').forEach((b) => {
        b.addEventListener('click', () => {
          tourStop();
          grepQuery = b.dataset.grep;
          const r = runGrep(grepQuery);
          const out = $('#grepOut'); if (out) out.innerHTML = grepOut(r);
          gRow.querySelectorAll('.chip').forEach((c) => c.classList.toggle('on', c.dataset.grep === grepQuery));
          wireGrepRows();
          // 3D 光束指向一条匹配
          if (r.matches.length) showRecallBeam(r.matches[0].id, r.matches[0].text);
        });
      });
    }
    wireGrepRows();
    // 进 ④ 就直接亮一条：默认查询的第一次命中
    if (grepQuery) {
      const r = runGrep(grepQuery);
      if (r.matches.length) showRecallBeam(r.matches[0].id, r.matches[0].text);
    }
  }
  function wireGrepRows() {
    document.querySelectorAll('#grepOut tr.hit').forEach((tr) => {
      tr.addEventListener('click', () => {
        const id = Number(tr.dataset.id);
        const m = ARCHIVE.find((x) => x.id === id);
        const out = $('#readOut');
        if (m && out) {
          out.innerHTML = '<pre style="margin-top:9px">#' + m.id + ' [' + esc(m.role) + '] ' + esc(m.ts) + '\n' + esc(m.text) + '</pre>';
        }
        if (m) showRecallBeam(id, m.text);
      });
    });
  }

  // ───────────────────────────── 3D 交互：召回光束 ─────────────────────────────
  function showRecallBeam(id, text) {
    returned.visible = true;
    const lab = returned.userData.label;
    // 重新造一个 label（更新文字有点贵，但只在点击时）
    const h = 1.25;
    const s = makeLabel('#' + id + ' ' + (text.length > 26 ? text.slice(0, 24) + '…' : text), '#9fe6ff', h);
    if (lab) scene.remove(lab);
    s.position.set(18, 5.5, TAPE_Z + 2);
    scene.add(s);
    returned.userData.label = s;

    // 位置：在带子上方一闪
    returned.scale.set(2.6, 1.6, 1.2);
    returned.position.set(18, 3.4, TAPE_Z + 1.6);
    returned.material.opacity = 1;

    recallLine.visible = true;
    const pts = [new THREE.Vector3(10, 1.8, TAPE_Z), new THREE.Vector3(0, -12, TAPE_Z)];
    recallLine.geometry.setFromPoints(pts);
  }

  // ───────────────────────────── 自动巡演 / 键盘 ─────────────────────────────
  let tourTimer = null;
  function tourStart() {
    tourStop();
    $('#tour').classList.add('live');
    $('#tour').textContent = '■ 停止巡演';
    tourTimer = setInterval(() => {
      setStage((stage + 1) % 4);
      if (stage === 0) { tourStop(); }
    }, 8000);
  }
  function tourStop() {
    if (tourTimer) clearInterval(tourTimer);
    tourTimer = null;
    const b = $('#tour');
    if (b) { b.classList.remove('live'); b.textContent = '▶ 自动巡演'; }
  }
  document.querySelectorAll('#stages button[data-stage]').forEach((b) => {
    b.addEventListener('click', () => { tourStop(); setStage(Number(b.dataset.stage)); });
  });
  const tourBtn = $('#tour');
  if (tourBtn) tourBtn.addEventListener('click', () => { if (tourTimer) tourStop(); else tourStart(); });
  window.addEventListener('keydown', (e) => {
    if (e.target && /INPUT|TEXTAREA/.test(e.target.tagName)) return;
    if (e.key >= '1' && e.key <= '4') { tourStop(); setStage(Number(e.key) - 1); }
    else if (e.key === ' ') { e.preventDefault(); if (tourTimer) tourStop(); else tourStart(); }
  });

  // ───────────────────────────── 尺寸 ─────────────────────────────
  function resize() {
    const w = window.innerWidth, h = window.innerHeight;
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
  }
  window.addEventListener('resize', resize);
  resize();

  // 数据时间戳
  const d = new Date(S.generatedAt);
  $('#stamp').innerHTML = 'store.js 生成于 <b>' + d.getFullYear() + '-' + pad2(d.getMonth() + 1) + '-' + pad2(d.getDate()) +
    ' ' + pad2(d.getHours()) + ':' + pad2(d.getMinutes()) + '</b> · ' + (W.days || 14) + ' 天 <b>' + fmt(W.rounds) + '</b> 轮 / <b>' +
    (W.sessions || 0) + '</b> 会话 · 命中 <b>' + pct2(W.hit || 0) + '</b>';

  // ───────────────────────────── 主循环 ─────────────────────────────
  let t = 0, lastT = 0;
  function frame(ms) {
    const now = (ms || 0) / 1000;
    const dt = Math.min(0.05, now - lastT || 0.016);
    lastT = now; t = now;

    // 相机缓动
    cam.r = lerp(cam.r, goal.r, 0.05);
    cam.theta = lerp(cam.theta, goal.theta, 0.05);
    cam.phi = lerp(cam.phi, goal.phi, 0.05);
    cam.tx = lerp(cam.tx, goal.tx, 0.05);
    cam.ty = lerp(cam.ty, goal.ty, 0.05);
    cam.tz = lerp(cam.tz, goal.tz, 0.05);
    applyCamera();

    // 水位缓动
    usage = lerp(usage, usageTarget, 0.06);
    refreshTank();
    tokenMat.uniforms.uTime.value = t;

    // 核心 / 段 / 闸门旋转
    if (sumGroup.visible) {
      core.rotation.y = t * 0.22;
      core.rotation.x = Math.sin(t * 0.2) * 0.25;
      for (const b of sectionBeads) {
        b.rotation.y = t * 0.5;
        b.position.y = CORE_POS.y + 1.6 + Math.sin(t * 1.1 + b.id) * 0.25;
      }
      for (const g of gates) g.rotation.y = t * 0.7;
      feedLine.material.opacity = 0.25 + 0.2 * Math.sin(t * 2.4);
    }

    // 带子：只有 ④ 会动（往地窖沉 / 重建）
    if (stage === 3) relaxSlabs(dt);
    else if (slabTarget.size) {
      relaxSlabs(dt);
      // 静止后清掉
    }

    if (recallLine.visible) {
      recallLine.material.opacity = 0.45 + 0.35 * Math.sin(t * 5.0);
      returned.rotation.y = t * 1.2;
    }

    updateTip();
    renderer.render(scene, camera);
    requestAnimationFrame(frame);
  }

  // 初始
  updateSplit(toolLastTok);   // 先算一遍（② 之前也用于 hover 状态）
  splitLive = false;
  paintTape();
  setStage(0);
  requestAnimationFrame(frame);
})();
