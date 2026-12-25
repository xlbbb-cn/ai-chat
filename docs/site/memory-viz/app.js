/* 自进化 × 记忆系统 — 3D 可视化
   数据   : store.js  （由 .data/scripts/memory-viz-data.cjs 从本工作区真实记忆库生成）
   3D     : three.bundle.js（three 0.187，IIFE）
   召回复算: 依据 src-tauri/src/tools/memory/hint.rs 的 tier / hit / phrase / confidence 公式
*/
(function () {
  'use strict';

  const THREE = window.THREE;
  const S = window.__STORE__;
  const $ = (s) => document.querySelector(s);
  if (!THREE || !S) {
    $('#panel').innerHTML = '<div class="card">缺少 three.bundle.js 或 store.js</div>';
    return;
  }

  // ───────────────────────────── 常量 ─────────────────────────────
  const KIND = {
    fact:     { c: [0.37, 0.78, 1.00], hex: '#5ec8ff', label: 'fact · 事实' },
    recipe:   { c: [0.49, 0.91, 0.53], hex: '#7ee787', label: 'recipe · 做法' },
    location: { c: [1.00, 0.82, 0.40], hex: '#ffd166', label: 'location · 位置' },
    pitfall:  { c: [1.00, 0.48, 0.61], hex: '#ff7b9c', label: 'pitfall · 坑' },
    note:     { c: [0.42, 0.66, 1.00], hex: '#8fb4ff', label: '笔记' },
    user:     { c: [0.78, 0.57, 0.92], hex: '#c792ea', label: '偏好' },
  };
  const CORE_HEX = '#9fe6ff';
  const BUDGET = 200, ITEM_CHARS = 48, MAXKW = 32, SEP = ' · ';
  const HINT_HEADER = 'MEMORY (matched, verify before relying';

  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const lerp = (a, b, t) => a + (b - a) * t;
  const rnd = (a, b) => a + Math.random() * (b - a);
  const gauss = () => { const u = 1 - Math.random(), v = Math.random(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(6.283185307 * v); };
  const norm3 = (v) => { const l = Math.hypot(v[0], v[1], v[2]) || 1; return [v[0] / l, v[1] / l, v[2] / l]; };
  const esc = (s) => String(s == null ? '' : s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const rgb = (c) => 'rgb(' + c.map((x) => Math.round(clamp(x, 0, 1) * 255)).join(',') + ')';
  const pad2 = (n) => (n < 10 ? '0' + n : '' + n);

  // ───────────────────────────── 数据 → 节点 ─────────────────────────────
  const NODES = [];
  const KIND_DIR = {
    fact:     norm3([ 0.35,  0.86,  0.36]),
    recipe:   norm3([-0.80,  0.42, -0.36]),
    location: norm3([ 0.80, -0.32,  0.58]),
    pitfall:  norm3([-0.44, -0.62, -0.64]),
  };

  S.evolution.forEach((e) => {
    const d = KIND_DIR[e.kind] || KIND_DIR.fact;
    const R = rnd(24, 31);
    const off = [gauss() * 4.0, gauss() * 4.0, gauss() * 4.0];
    NODES.push({
      p: [d[0] * R + off[0], d[1] * R + off[1], d[2] * R + off[2]],
      base: (KIND[e.kind] || KIND.fact).c,
      col: (KIND[e.kind] || KIND.fact).c.slice(),
      size: 1.35 + e.importance * 0.30 + (e.pinned ? 0.7 : 0),
      alpha: clamp(0.28 + e.confidence * 0.15, 0.3, 1),
      scope: 'evolution', kind: e.kind, ref: e,
      phase: Math.random() * 6.283, pulse: 0, pulseTarget: 0,
      stageDim: 1, recallDim: 1, effectAlpha: 1, vis: 1, moving: false,
    });
  });
  S.repo.forEach((n, i) => {
    const a = (i / Math.max(1, S.repo.length)) * 6.283 + gauss() * 0.05;
    const R = 15.2 + gauss() * 1.15;
    NODES.push({
      p: [Math.cos(a) * R, gauss() * 2.1, Math.sin(a) * R],
      base: KIND.note.c, col: KIND.note.c.slice(),
      size: 1.12, alpha: 0.62,
      scope: 'repo', kind: 'note', ref: n,
      phase: Math.random() * 6.283, pulse: 0, pulseTarget: 0,
      stageDim: 1, recallDim: 1, effectAlpha: 1, vis: 1, moving: false,
    });
  });
  S.user.forEach((n, i) => {
    const a = (i / S.user.length) * 6.283 + 0.55;
    NODES.push({
      p: [Math.cos(a) * 8.7, gauss() * 1.2, Math.sin(a) * 8.7],
      base: KIND.user.c, col: KIND.user.c.slice(),
      size: 1.85, alpha: 0.86,
      scope: 'user', kind: 'note', ref: n,
      phase: Math.random() * 6.283, pulse: 0, pulseTarget: 0,
      stageDim: 1, recallDim: 1, effectAlpha: 1, vis: 1, moving: false,
    });
  });
  NODES.forEach((n) => { n.home = n.p.slice(); });

  const NODE_BY_REF = new Map();
  NODES.forEach((n, i) => NODE_BY_REF.set(n.ref, i));

  const COUNT = NODES.length;
  const gPos = new Float32Array(COUNT * 3);
  const gCol = new Float32Array(COUNT * 3);
  const gSize = new Float32Array(COUNT);
  const gAlpha = new Float32Array(COUNT);
  const gPulse = new Float32Array(COUNT);
  const gPhase = new Float32Array(COUNT);
  NODES.forEach((n, i) => {
    gPos[i * 3] = n.p[0]; gPos[i * 3 + 1] = n.p[1]; gPos[i * 3 + 2] = n.p[2];
    gCol[i * 3] = n.col[0]; gCol[i * 3 + 1] = n.col[1]; gCol[i * 3 + 2] = n.col[2];
    gSize[i] = n.size; gAlpha[i] = n.alpha; gPhase[i] = n.phase;
  });

  // ───────────────────────────── 渲染器 / 相机 ─────────────────────────────
  const canvas = $('#gl');
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: false });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.setClearColor(0x04060c, 1);

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(52, 1, 0.5, 5000);

  const cam = { r: 30, theta: 0.62, phi: 1.22 };
  const goal = { r: 30, theta: 0.62, phi: 1.22 };
  const STAGE_CAM = [
    { r: 27, phi: 1.22, theta: 0.62 },
    { r: 66, phi: 1.06, theta: 0.86 },
    { r: 54, phi: 1.30, theta: 2.30 },
    { r: 96, phi: 0.86, theta: 0.30 },
  ];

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
    const font = '600 46px "Segoe UI",system-ui,"Microsoft YaHei",sans-serif';
    probe.font = font;
    const tw = Math.ceil(probe.measureText(text).width);
    const c = document.createElement('canvas');
    c.width = tw + pad * 2; c.height = 78;
    const x = c.getContext('2d');
    x.font = font;
    x.textBaseline = 'middle';
    x.shadowColor = hex; x.shadowBlur = 16;
    x.fillStyle = 'rgba(255,255,255,.94)';
    x.fillText(text, pad, 42);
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

  // ───────────────────────────── 记忆点阵 ─────────────────────────────
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(gPos, 3));
  geo.setAttribute('aColor', new THREE.BufferAttribute(gCol, 3));
  geo.setAttribute('aSize', new THREE.BufferAttribute(gSize, 1));
  geo.setAttribute('aAlpha', new THREE.BufferAttribute(gAlpha, 1));
  geo.setAttribute('aPulse', new THREE.BufferAttribute(gPulse, 1));
  geo.setAttribute('aPhase', new THREE.BufferAttribute(gPhase, 1));

  const pointMat = new THREE.ShaderMaterial({
    uniforms: {
      uTime: { value: 0 },
      uPixelRatio: { value: renderer.getPixelRatio() },
    },
    vertexShader: [
      'attribute vec3 aColor;',
      'attribute float aSize;',
      'attribute float aAlpha;',
      'attribute float aPulse;',
      'attribute float aPhase;',
      'uniform float uTime;',
      'uniform float uPixelRatio;',
      'varying vec3 vColor;',
      'varying float vAlpha;',
      'void main() {',
      '  vColor = aColor;',
      '  float tw = 0.86 + 0.14 * sin(uTime * 1.7 + aPhase);',
      '  vAlpha = aAlpha * (0.82 + 0.18 * tw) * (1.0 + aPulse * 1.8);',
      '  vec4 mv = modelViewMatrix * vec4(position, 1.0);',
      '  float ps = aSize * (1.0 + 0.20 * tw + aPulse * 1.1) * uPixelRatio * 270.0 / max(-mv.z, 1.0);',
      '  gl_PointSize = clamp(ps, 1.0, 78.0);',
      '  gl_Position = projectionMatrix * mv;',
      '}',
    ].join('\n'),
    fragmentShader: [
      'varying vec3 vColor;',
      'varying float vAlpha;',
      'void main() {',
      '  vec2 c = gl_PointCoord - 0.5;',
      '  float d = length(c);',
      '  if (d > 0.5) discard;',
      '  float core = smoothstep(0.17, 0.0, d);',
      '  float halo = smoothstep(0.5, 0.08, d) * 0.55;',
      '  float a = clamp(core + halo, 0.0, 1.0) * vAlpha;',
      '  gl_FragColor = vec4(vColor * (0.55 + core * 1.25), a);',
      '}',
    ].join('\n'),
    transparent: true,
    depthWrite: false,
    blending: THREE.AdditiveBlending,
  });

  const points = new THREE.Points(geo, pointMat);
  scene.add(points);

  // ───────────────────────────── 星野 ─────────────────────────────
  (function stars() {
    const N = 900;
    const pos = new Float32Array(N * 3);
    for (let i = 0; i < N; i++) {
      const d = norm3([gauss(), gauss(), gauss()]);
      const r = rnd(320, 900);
      pos[i * 3] = d[0] * r; pos[i * 3 + 1] = d[1] * r; pos[i * 3 + 2] = d[2] * r;
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    const m = new THREE.PointsMaterial({
      map: glowTex(), size: 2.2, sizeAttenuation: true, color: 0x7ea8d8,
      transparent: true, opacity: 0.30, blending: THREE.AdditiveBlending, depthWrite: false,
    });
    const s = new THREE.Points(g, m);
    scene.add(s);
  })();

  // ───────────────────────────── 核心（本轮会话） ─────────────────────────────
  const core = new THREE.Mesh(
    new THREE.IcosahedronGeometry(2.6, 1),
    new THREE.MeshBasicMaterial({ color: 0x59c8ff, wireframe: true, transparent: true, opacity: 0.55 })
  );
  scene.add(core);

  const coreInner = new THREE.Mesh(
    new THREE.SphereGeometry(1.5, 24, 16),
    new THREE.MeshBasicMaterial({ color: 0x12354f, transparent: true, opacity: 0.55 })
  );
  scene.add(coreInner);

  const coreGlow = new THREE.Sprite(new THREE.SpriteMaterial({
    map: glowTex(), color: 0x3fb6ff, transparent: true, opacity: 0.5,
    blending: THREE.AdditiveBlending, depthWrite: false,
  }));
  coreGlow.scale.set(17, 17, 1);
  scene.add(coreGlow);

  // 提示环（注入的指针就落在这圈上）
  const hintRing = new THREE.Mesh(
    new THREE.TorusGeometry(5.0, 0.042, 6, 140),
    new THREE.MeshBasicMaterial({ color: 0x9fe6ff, transparent: true, opacity: 0.32, blending: THREE.AdditiveBlending, depthWrite: false })
  );
  hintRing.rotation.x = Math.PI / 2;
  scene.add(hintRing);

  // ───────────────────────────── 轨道圈 / 壳 ─────────────────────────────
  function ringLine(radius, color, opacity, segments) {
    const pts = [];
    const n = segments || 128;
    for (let i = 0; i < n; i++) {
      const a = (i / n) * 6.283185307;
      pts.push(new THREE.Vector3(Math.cos(a) * radius, 0, Math.sin(a) * radius));
    }
    const g = new THREE.BufferGeometry().setFromPoints(pts);
    const m = new THREE.LineBasicMaterial({ color: color, transparent: true, opacity: opacity, blending: THREE.AdditiveBlending, depthWrite: false });
    return new THREE.LineLoop(g, m);
  }
  const userRing = ringLine(8.7, 0xc792ea, 0.16); scene.add(userRing);
  const repoRing = ringLine(15.2, 0x7fb0ff, 0.14); scene.add(repoRing);
  const evoShell = new THREE.Mesh(
    new THREE.SphereGeometry(27.5, 28, 18),
    new THREE.MeshBasicMaterial({ color: 0x4a86c8, wireframe: true, transparent: true, opacity: 0.035, depthWrite: false })
  );
  scene.add(evoShell);

  // ───────────────────────────── 维护环（sweeper · 只在④亮） ─────────────────────────────
  const sweepGroup = new THREE.Group();
  sweepGroup.rotation.set(0.52, 0.0, 0.34);
  scene.add(sweepGroup);
  const sweepPath = ringLine(31.0, 0xffd166, 0.10, 160);
  sweepGroup.add(sweepPath);
  const sweepDot = new THREE.Sprite(new THREE.SpriteMaterial({
    map: glowTex(), color: 0xffd166, transparent: true, opacity: 0.9,
    blending: THREE.AdditiveBlending, depthWrite: false,
  }));
  sweepDot.scale.set(6, 6, 1);
  sweepGroup.add(sweepDot);
  sweepGroup.visible = false;

  // ───────────────────────────── 技能（consolidate 的归档处） ─────────────────────────────
  const skillGroup = new THREE.Group();
  const skillsN = Math.max(1, (S.skills || []).length);
  const skillMeshes = [];
  for (let i = 0; i < skillsN; i++) {
    const m = new THREE.Mesh(
      new THREE.OctahedronGeometry(1.25, 0),
      new THREE.MeshBasicMaterial({ color: 0xa9f0c3, wireframe: true, transparent: true, opacity: 0.65 })
    );
    const c = (i % 3) - 1, r = Math.floor(i / 3);
    m.position.set(-20 + c * 3.4, 15 + r * 3.0, -6 + c * 1.6);
    m.userData.spin = rnd(0.25, 0.7);
    skillGroup.add(m);
    skillMeshes.push(m);
  }
  scene.add(skillGroup);

  // ───────────────────────────── 场景标签 ─────────────────────────────
  const labels = [];
  function addLabel(text, hex, pos, h) {
    const s = makeLabel(text, hex, h || 2.1);
    s.position.set(pos[0], pos[1], pos[2]);
    scene.add(s);
    labels.push({ sprite: s, base: pos.slice() });
  }
  addLabel('session · 本轮', CORE_HEX, [0, 4.6, 0], 1.6);
  const ua = 0.62;
  addLabel('user · ' + S.stats.user.n, '#c792ea', [Math.cos(ua) * 11.4, 2.4, Math.sin(ua) * 11.4], 1.9);
  addLabel('repo · ' + S.stats.repo.n, '#8fb4ff', [Math.cos(ua) * 18.6, 2.4, Math.sin(ua) * 18.6], 1.9);
  addLabel('evolution · ' + S.stats.evolution.n, '#5ec8ff', [0, 34.5, 0], 2.3);
  addLabel('skills · ' + skillsN, '#a9f0c3', [-20, 23.5, -6], 2.1);

  // ───────────────────────────── 光束 + 注入指针点 ─────────────────────────────
  const MAXBEAM = 14;
  const beamPos = new Float32Array(MAXBEAM * 6);
  const beamCol = new Float32Array(MAXBEAM * 6);
  const beamGeo = new THREE.BufferGeometry();
  beamGeo.setAttribute('position', new THREE.BufferAttribute(beamPos, 3));
  beamGeo.setAttribute('color', new THREE.BufferAttribute(beamCol, 3));
  beamGeo.setDrawRange(0, 0);
  const beamMat = new THREE.LineBasicMaterial({
    vertexColors: true, transparent: true, opacity: 0.42,
    blending: THREE.AdditiveBlending, depthWrite: false,
  });
  const beams = new THREE.LineSegments(beamGeo, beamMat);
  scene.add(beams);

  const MAXTOK = 20;
  const tokPos = new Float32Array(MAXTOK * 3);
  const tokGeo = new THREE.BufferGeometry();
  tokGeo.setAttribute('position', new THREE.BufferAttribute(tokPos, 3));
  tokGeo.setDrawRange(0, 0);
  const tokMat = new THREE.PointsMaterial({
    map: glowTex(), size: 1.45, sizeAttenuation: true, color: 0xbdf3ff,
    transparent: true, opacity: 0.95, blending: THREE.AdditiveBlending, depthWrite: false,
  });
  const hintTokens = new THREE.Points(tokGeo, tokMat);
  scene.add(hintTokens);

  // ───────────────────────────── 舞台状态 ─────────────────────────────
  let stage = 0;
  let tourTimer = null;
  let lastRecall = null;

  function applyStageVisuals() {
    for (const n of NODES) {
      n.stageDim = stage === 0 ? (n.scope === 'user' ? 1 : n.scope === 'repo' ? 0.45 : 0.16) : 1;
      n.recallDim = 1;
      n.pulseTarget = 0;
    }
    sweepGroup.visible = stage === 3;
    evoShell.visible = stage !== 0;
    beams.visible = stage === 2;
    hintTokens.visible = stage !== 1;
    hintRing.material.opacity = stage === 0 ? 0.5 : stage === 2 ? 0.32 : 0.16;
    labels.forEach((l) => {
      l.sprite.material.opacity = (stage === 1 || stage === 3) ? 0.9 : stage === 2 ? 0.4 : 0.6;
    });
    if (stage !== 2) {
      beamGeo.setDrawRange(0, 0);
      tokGeo.setDrawRange(0, 0);
    } else if (lastRecall) {
      paintRecall(lastRecall);
    }
    if (stage === 3) startEffects();
  }

  function setGoalForStage(idx) {
    const g = STAGE_CAM[idx];
    goal.r = g.r; goal.phi = g.phi; goal.theta = g.theta;
  }

  function setStage(idx) {
    stage = idx;
    document.body.dataset.stage = String(idx);
    document.querySelectorAll('#stages button[data-stage]').forEach((b) => {
      b.classList.toggle('on', Number(b.dataset.stage) === idx);
    });
    setGoalForStage(idx);
    applyStageVisuals();
    renderPanel();
  }

  // ───────────────────────────── 交互：拖拽 / 缩放 / 悬停 ─────────────────────────────
  let dragging = false, lastX = 0, lastY = 0, moved = 0;
  canvas.addEventListener('pointerdown', (e) => {
    dragging = true; lastX = e.clientX; lastY = e.clientY; moved = 0;
    canvas.setPointerCapture(e.pointerId);
  });
  canvas.addEventListener('pointerup', (e) => {
    dragging = false;
    try { canvas.releasePointerCapture(e.pointerId); } catch (_) {}
  });
  canvas.addEventListener('pointermove', (e) => {
    if (dragging) {
      const dx = e.clientX - lastX, dy = e.clientY - lastY;
      moved += Math.abs(dx) + Math.abs(dy);
      lastX = e.clientX; lastY = e.clientY;
      goal.theta -= dx * 0.006;
      goal.phi = clamp(goal.phi - dy * 0.005, 0.12, Math.PI - 0.12);
      cam.theta = goal.theta; cam.phi = goal.phi;
    }
    pointer.x = (e.clientX / window.innerWidth) * 2 - 1;
    pointer.y = -(e.clientY / window.innerHeight) * 2 + 1;
    pointer.sx = e.clientX; pointer.sy = e.clientY;
    pointer.on = true;
  });
  canvas.addEventListener('pointerleave', () => { pointer.on = false; hideTip(); });
  canvas.addEventListener('wheel', (e) => {
    e.preventDefault();
    goal.r = clamp(goal.r * (1 + Math.sign(e.deltaY) * 0.08), 12, 220);
  }, { passive: false });

  const pointer = { x: 0, y: 0, sx: 0, sy: 0, on: false };
  const ray = new THREE.Raycaster();
  ray.params.Points = { threshold: 1.9 };
  const tip = $('#tip');
  let tipIdx = -1;
  function hideTip() { tip.style.display = 'none'; tipIdx = -1; }

  function updateTip() {
    if (!pointer.on || dragging) return hideTip();
    ray.setFromCamera(new THREE.Vector2(pointer.x, pointer.y), camera);
    const hits = ray.intersectObject(points, false);
    const hit = hits.find((h) => h.index != null && NODES[h.index].vis > 0.5 && !NODES[h.index].hidden);
    if (!hit) return hideTip();
    const idx = hit.index, n = NODES[idx];
    if (idx !== tipIdx) {
      tipIdx = idx;
      const ref = n.ref || {};
      const colorHex = rgb(n.col);
      let meta = '';
      if (n.scope === 'evolution') {
        meta = '<span class="scope" style="background:' + colorHex + '22;color:' + colorHex + '">' + esc(n.kind) + '</span>'
          + 'c' + ref.confidence + ' · imp ' + ref.importance + ' · uses ' + ref.uses
          + (ref.pinned ? ' · pinned' : '') + '<br>source ' + esc(ref.source || '') + ' · ' + esc(ref.updated || '');
      } else {
        meta = '<span class="scope" style="background:' + colorHex + '22;color:' + colorHex + '">' + esc(n.scope) + '</span>'
          + 'file-backed note · 无置信元数据（按 c3 入场）';
      }
      const sameWords = (ref.title || '') === (ref.key || '');
      tip.innerHTML = '<div class="k">' + esc(ref.key || '') + '</div>'
        + (sameWords ? '' : '<div class="t">' + esc(ref.title || '') + '</div>')
        + '<div class="m">' + meta + '</div>';
      tip.style.display = 'block';
    }
    const w = 330, hh = 92;
    tip.style.left = Math.min(pointer.sx + 16, window.innerWidth - w - 12) + 'px';
    tip.style.top = Math.min(pointer.sy + 14, window.innerHeight - hh - 12) + 'px';
  }

  // ───────────────────────────── 召回：分词 / 别名 / 打分 ─────────────────────────────
  const ALIAS = new Map();
  const CN_DICT = new Set();
  const EXTRA_CN = [
    '记忆', '召回', '中文', '提问', '命中', '命中率', '置信', '归档', '技能', '维护', '轮次',
    '验证', '命令', '失败', '成功', '窗口', '顺序', '事件', '为什么', '怎么', '如何', '什么',
    '时候', '原因', '问题', '方案', '改法', '做法', '结构', '路径', '文件', '测试', '构建',
    '渲染', '面板', '主题', '颜色', '模型', '会话', '缓存', '配置', '错误', '修复', '审查',
    '计划', '脚本', '服务', '日志', '定时', '待办', '前端', '后端', '数据', '接口', '查询',
    '排序', '打分', '重要', '删除', '备份', '版本', '安装', '崩溃', '性能', '延迟', '停止',
    '清空', '清除', '消息', '附件', '图片', '语音', '工作区', '界面', '工具栏', '对话', '代理',
    '解析', '正文', '指针', '注入', '预算', '字符', '标题', '标签', '条目', '笔记', '工具',
  ];
  const STOP_CN = new Set([
    '为什么', '怎么', '如何', '什么', '一个', '这个', '那个', '现在', '之前', '以后', '可以',
    '我们', '你们', '他们', '已经', '还是', '或者', '因为', '所以', '但是', '然后', '一下',
    '继续', '帮我', '请看', '这样', '那样', '是不是', '有没有', '时候', '多少', '能够', '需要',
    '不要', '不是', '没有', '就是', '这些', '那些', '以及', '如果', '关于', '到底', '究竟',
  ]);
  const STOP_EN = new Set([
    'the', 'a', 'an', 'to', 'is', 'are', 'was', 'were', 'of', 'in', 'on', 'for', 'and', 'or',
    'it', 'this', 'that', 'with', 'as', 'be', 'by', 'at', 'from', 'not', 'but', 'if', 'then',
    'so', 'how', 'why', 'what', 'when', 'which', 'do', 'does', 'did', 'can', 'my', 'me',
  ]);

  S.termGroups.forEach((g) => {
    g.forEach((t) => {
      ALIAS.set(t, g.filter((x) => x !== t));
      if (/[\u4e00-\u9fff]/.test(t)) CN_DICT.add(t);
    });
  });
  EXTRA_CN.forEach((w) => CN_DICT.add(w));

  function stem(w) {
    if (w.length <= 3) return w;
    const sufs = ['ations', 'ation', 'ings', 'ing', 'ers', 'er', 'ies', 'ied', 'ed', 'es', 's'];
    for (const suf of sufs) {
      if (w.endsWith(suf) && w.length - suf.length >= 3) {
        let base = w.slice(0, w.length - suf.length);
        if (suf === 'ies' || suf === 'ied') base += 'y';
        return base;
      }
    }
    return w;
  }

  // jieba + Snowball 的浏览器近似：词表最长匹配 + 二元组兜底 + 英文轻量词干
  function tokenizeMulti(text, keepRepeats) {
    const raw = [];
    const s = String(text || '').toLowerCase();
    const latin = s.match(/[a-z0-9_]+/g) || [];
    for (const w of latin) {
      if (STOP_EN.has(w)) continue;
      raw.push(stem(w));
    }
    const cjkRuns = s.match(/[\u4e00-\u9fff]+/g) || [];
    for (const run of cjkRuns) {
      let i = 0;
      while (i < run.length) {
        let matched = null;
        for (let L = Math.min(4, run.length - i); L >= 2; L--) {
          const cand = run.slice(i, i + L);
          if (CN_DICT.has(cand)) { matched = cand; break; }
        }
        if (matched) {
          if (!STOP_CN.has(matched)) raw.push(matched);
          i += matched.length;
        } else {
          if (i + 1 < run.length) {
            const bg = run.slice(i, i + 2);
            if (!STOP_CN.has(bg)) raw.push(bg);
          }
          i += 1;
        }
      }
    }
    const out = [];
    const push = (t) => {
      if (!t) return;
      if (!keepRepeats && out.indexOf(t) >= 0) return;
      out.push(t);
    };
    for (const w of raw) {
      push(w);
      const al = ALIAS.get(w);
      if (al) for (const a of al) push(a);
    }
    if (!keepRepeats) out.sort();
    return out;
  }

  function tokenize(text) { return tokenizeMulti(text, false); }

  // 候选池：hint 的候选（低信任 c<=2 的进化条目被排除；repo/user 笔记按 c3 入场）
  const CANDIDATES = [];
  for (const e of S.evolution) {
    if (e.confidence <= 2) continue;
    if (e.key === 'maintenance-progress') continue;
    CANDIDATES.push({
      scope: 'evolution', key: e.key, title: e.title, rawTitle: e.title,
      tags: e.tags.concat(e.aliases || []), body: e.body,
      confidence: e.confidence, importance: e.importance,
      verified: e.source !== 'auto', source: e.source, kind: e.kind, ref: e,
    });
  }
  for (const n of S.repo) {
    CANDIDATES.push({
      scope: 'repo', key: n.key, title: n.title, rawTitle: n.title,
      tags: n.tags, body: n.body, confidence: 3, importance: 3,
      verified: true, source: 'file', kind: 'note', ref: n,
    });
  }
  for (const n of S.user) {
    CANDIDATES.push({
      scope: 'user', key: n.key, title: n.title, rawTitle: n.title,
      tags: n.tags, body: n.body, confidence: 3, importance: 3,
      verified: true, source: 'file', kind: 'note', ref: n,
    });
  }

  function fieldsOf(c) {
    if (!c._f) {
      c._f = [
        tokenize(c.key),
        tokenize(c.rawTitle),
        tokenize(c.tags.join(' ')),
        tokenize(c.body),
      ];
    }
    return c._f;
  }

  function phraseMatch(nameTokens, ordered) {
    if (ordered.length < 2 || nameTokens.length < 2) return false;
    for (let i = 0; i + 1 < ordered.length; i++) {
      const a = ordered[i], b = ordered[i + 1];
      let seen = -1;
      for (let j = 0; j < nameTokens.length; j++) {
        if (nameTokens[j] === a) seen = j;
        else if (seen >= 0 && nameTokens[j] === b) return true;
      }
    }
    return false;
  }

  function clipTitle(t) {
    const one = String(t || '').replace(/\s+/g, ' ').trim();
    const chars = Array.from(one);
    return chars.length > ITEM_CHARS ? chars.slice(0, ITEM_CHARS - 1).join('') + '…' : one;
  }

  function hintHeader(omitted) {
    return HINT_HEADER + (omitted > 0 ? ', +' + omitted + ' more' : '') + '): ';
  }

  // render_hint：逐条累加标题与分隔符，与 header 一起算进 200 字符预算
  function renderHint(ranked) {
    let placed = 0, titlesChars = 0;
    for (let i = 1; i <= ranked.length; i++) {
      const omitted = ranked.length - i;
      titlesChars += Array.from(ranked[i - 1].title).length;
      if (i > 1) titlesChars += SEP.length;
      if (titlesChars + hintHeader(omitted).length > BUDGET) break;
      placed = i;
    }
    if (!placed) return null;
    const titles = ranked.slice(0, placed).map((c) => c.title);
    return {
      text: hintHeader(ranked.length - placed) + titles.join(SEP),
      placed: placed,
      omitted: ranked.length - placed,
      chars: hintHeader(ranked.length - placed).length + titles.join(SEP).length,
    };
  }

  function scoreCandidate(c, kw, ordered) {
    const f = fieldsOf(c);
    const tierHit = [false, false, false, false];
    const matched = new Set();
    for (let i = 0; i < 4; i++) {
      for (const t of f[i]) {
        if (kw.has(t)) { tierHit[i] = true; matched.add(t); }
      }
    }
    if (!matched.size) return null;
    const tier = (tierHit[0] || tierHit[1]) ? 3 : tierHit[2] ? 2 : 1;
    const hits = matched.size;
    if (!(tier > 1 || hits >= 2)) return null; // is_credible
    const phrase = phraseMatch(f[0].concat(f[1]), ordered);
    const score = tier * 12 + Math.min(hits, 4) * 4 + (phrase ? 8 : 0) + c.confidence;
    return { tier: tier, hits: hits, phrase: phrase, score: score, matched: Array.from(matched) };
  }

  function pickKeywords(tokens) {
    // 候选词按 df 稀少优先截到 32 个（hint.rs 的 pick_hint_keywords）
    if (tokens.length <= MAXKW) return tokens.slice();
    const df = new Map();
    for (const c of CANDIDATES) {
      const f = fieldsOf(c);
      const seen = new Set();
      for (const arr of f) for (const t of arr) if (!seen.has(t)) { seen.add(t); df.set(t, (df.get(t) || 0) + 1); }
    }
    const n = CANDIDATES.length;
    const idf = (t) => Math.log((1 + n) / (1 + (df.get(t) || 0)));
    return tokens
      .filter((t) => df.has(t))
      .sort((a, b) => idf(b) - idf(a) || Array.from(b).length - Array.from(a).length)
      .slice(0, MAXKW);
  }

  function runRecall(querytext) {
    const q = String(querytext || '');
    const ordered = tokenizeMulti(q, true);
    const all = tokenize(q);
    const kwArr = pickKeywords(all.filter((t) => Array.from(t).length >= 2));
    const kw = new Set(kwArr);

    const matches = [];
    for (const c of CANDIDATES) {
      const r = scoreCandidate(c, kw, ordered);
      if (!r) continue;
      matches.push({
        c: c, tier: r.tier, hits: r.hits, phrase: r.phrase, score: r.score,
        matched: r.matched, title: clipTitle(c.title),
      });
    }
    matches.sort((a, b) =>
      b.score - a.score
      || b.c.confidence - a.c.confidence
      || (b.c.verified ? 1 : 0) - (a.c.verified ? 1 : 0)
      || b.c.importance - a.c.importance
      || (a.c.key < b.c.key ? -1 : 1));

    const hint = renderHint(matches);
    return {
      query: q, kwArr: kwArr, kw: kw, ordered: ordered,
      matches: matches, hint: hint,
      candidates: CANDIDATES.length,
      droppedLowTrust: S.evolution.filter((e) => e.confidence <= 2).length,
    };
  }

  // 在 3D 里画出这次召回：命中的点脉冲、其余变暗、光束连到提示环
  function paintRecall(res) {
    for (const n of NODES) { n.recallDim = 0.16; n.pulseTarget = 0; }
    const top = res.matches.slice(0, MAXBEAM);
    for (const m of top) {
      const idx = NODE_BY_REF.get(m.c.ref);
      if (idx != null) {
        const n = NODES[idx];
        if (!n.hidden) { n.recallDim = 1; n.pulseTarget = 0.55; }
      }
    }
    // 光束
    let b = 0;
    for (const m of top) {
      const idx = NODE_BY_REF.get(m.c.ref);
      if (idx == null) continue;
      const n = NODES[idx];
      if (n.hidden) continue;
      const a = Math.atan2(n.home[2], n.home[0]);
      const hx = Math.cos(a) * 5.6, hz = Math.sin(a) * 5.6;
      beamPos[b * 6] = n.home[0]; beamPos[b * 6 + 1] = n.home[1]; beamPos[b * 6 + 2] = n.home[2];
      beamPos[b * 6 + 3] = hx; beamPos[b * 6 + 4] = 0; beamPos[b * 6 + 5] = hz;
      const col = n.base;
      for (let k = 0; k < 2; k++) {
        beamCol[b * 6 + k * 3] = col[0]; beamCol[b * 6 + k * 3 + 1] = col[1]; beamCol[b * 6 + k * 3 + 2] = col[2];
      }
      b++;
    }
    beamGeo.attributes.position.needsUpdate = true;
    beamGeo.attributes.color.needsUpdate = true;
    beamGeo.setDrawRange(0, b * 2);

    // 提示环上的落点：真正进了 200 字符预算的那些
    const placed = res.hint ? res.hint.placed : 0;
    const n0 = 0.75;
    for (let i = 0; i < Math.min(placed, MAXTOK); i++) {
      const a = n0 + (i / Math.max(1, placed)) * 6.283;
      tokPos[i * 3] = Math.cos(a) * 5.6;
      tokPos[i * 3 + 1] = 0;
      tokPos[i * 3 + 2] = Math.sin(a) * 5.6;
    }
    tokGeo.attributes.position.needsUpdate = true;
    tokGeo.setDrawRange(0, Math.min(placed, MAXTOK));
  }

  // ───────────────────────────── ④ 进化的示意动画 ─────────────────────────────
  const effects = [];
  let mergesLeft = 26;   // 示意：一次维护回合的删除/合并量级（真实上限 40）
  let sweepAngle = 0;
  let nextEffectAt = 0;

  function startEffects() {
    nextEffectAt = performance.now() + 800;
  }

  function pickEvoNode(pred) {
    const pool = [];
    for (let i = 0; i < COUNT; i++) {
      const n = NODES[i];
      if (n.scope !== 'evolution' || n.hidden) continue;
      if (pred && !pred(n)) continue;
      pool.push(i);
    }
    if (!pool.length) return -1;
    return pool[Math.floor(Math.random() * pool.length)];
  }

  function spawnEffect(now) {
    const roll = Math.random();
    if (roll < 0.42 && mergesLeft > 0) {
      // 合并重复：一个条目飞进另一个，然后消失
      const dst = pickEvoNode((n) => n.kind === 'pitfall');
      const src = pickEvoNode((n) => n.kind === 'pitfall');
      if (dst < 0 || src < 0 || dst === src) return;
      mergesLeft--;
      effects.push({ type: 'merge', i: src, j: dst, t0: now, dur: 1500, from: NODES[src].home.slice(), to: NODES[dst].home.slice() });
      NODES[dst].pulseTarget = 0.8;
    } else if (roll < 0.72) {
      // 新增：从核心长出一个新条目
      const i = pickEvoNode((n) => n.kind === 'fact');
      if (i < 0) return;
      effects.push({ type: 'add', i: i, t0: now, dur: 1700, from: [0, 0, 0], to: NODES[i].home.slice() });
    } else {
      // 冲突：被推翻的条目闪红消失，原地以 confidence 2 重存
      const i = pickEvoNode();
      if (i < 0) return;
      effects.push({ type: 'conflict', i: i, t0: now, dur: 1900 });
    }
  }

  function stepEffects(now) {
    if (stage !== 3) { effects.length = 0; return; }
    if (now >= nextEffectAt) {
      nextEffectAt = now + rnd(900, 1900);
      spawnEffect(now);
    }
    let moved = false;
    for (let k = effects.length - 1; k >= 0; k--) {
      const e = effects[k];
      const p = clamp((now - e.t0) / e.dur, 0, 1);
      const n = NODES[e.i];
      if (e.type === 'merge') {
        const dst = NODES[e.j];
        const ease = p * p * (3 - 2 * p);
        n.moving = true; moved = true;
        n.p[0] = lerp(e.from[0], e.to[0], ease);
        n.p[1] = lerp(e.from[1], e.to[1], ease);
        n.p[2] = lerp(e.from[2], e.to[2], ease);
        n.effectAlpha = 1 - ease;
        if (p >= 1) {
          n.effectAlpha = 0; n.vis = 0; n.hidden = true; n.moving = false;
          dst.pulseTarget = 0;
          effects.splice(k, 1);
        }
      } else if (e.type === 'add') {
        const ease = 1 - Math.pow(1 - p, 2);
        n.moving = true; moved = true;
        n.p[0] = lerp(e.from[0], e.to[0], ease);
        n.p[1] = lerp(e.from[1], e.to[1], ease);
        n.p[2] = lerp(e.from[2], e.to[2], ease);
        n.effectAlpha = p < 0.15 ? p / 0.15 : 1;
        if (p >= 1) {
          n.moving = false; n.p = n.home.slice();
          n.pulseTarget = 0.9;
          effects.splice(k, 1);
        }
      } else if (e.type === 'conflict') {
        n.col = [1.0, 0.30, 0.36];
        n.effectAlpha = p < 0.45 ? 1 - p / 0.45 : (p - 0.45) / 0.35 * 0.85;
        if (p >= 1) {
          n.col = n.base.slice();
          n.effectAlpha = 0.85;
          n.pulseTarget = 0.7;
          effects.splice(k, 1);
        }
      }
    }
    return moved;
  }

  // ───────────────────────────── 面板文字（真实数据） ─────────────────────────────
  const EVO = S.stats.evolution;
  const REPO = S.stats.repo;
  const USER = S.stats.user;

  function barsFrom(hist, order, colorOf, fmtLabel) {
    const max = Math.max.apply(null, order.map((k) => hist[k] || 0)) || 1;
    return order.map((k) => {
      const v = hist[k] || 0;
      const color = colorOf ? colorOf(k) : 'var(--core)';
      return '<div class="bar" style="color:' + color + '">'
        + '<span class="lbl" style="color:var(--dim)">' + esc(fmtLabel ? fmtLabel(k) : k) + '</span>'
        + '<span class="track"><span class="fill" style="width:' + Math.max(2, (v / max) * 100).toFixed(1) + '%"></span></span>'
        + '<span class="val">' + v + '</span></div>';
    }).join('');
  }

  function flow(steps) {
    return '<div class="flow">' + steps.map((s, i) =>
      (i ? '<div class="arrow"></div>' : '')
      + '<div class="node"><div class="num">' + (i + 1) + '</div>'
      + '<div class="body">' + s + '</div></div>').join('') + '</div>';
  }

  function stat(v, label, sub) {
    return '<div class="stat"><b>' + esc(v) + '</b><span>' + label + '</span>'
      + (sub ? '<i>' + sub + '</i>' : '') + '</div>';
  }

  function panelStage0() {
    const t = S.traces;
    const sample = t.samples && t.samples[0];
    return ''
      + '<h2>① 工作循环 · 记忆在请求路径上的位置</h2>'
      + '<div class="lead">它不是"把记忆全塞进上下文"，而是每次提问前只放一条 <em>200 字符的单行指针</em>，指向名字和这条消息撞上的记忆；<em>正文按需取</em>。</div>'
      + '<div class="card"><h3>一个回合里的记忆动线</h3>'
      + flow([
        '用户消息进来（<b>原样</b>，还没动）',
        '<b>构建 hint</b>：分词 → 双语别名桥 → 三级匹配 → 打分排序 → 预算裁剪（<b>只读</b>，不写任何条目）',
        '把那一行 <b>前缀到最新一条用户消息</b>，模型看到的是「指针」不是正文',
        '模型自己调 <code>memory search</code> / <code>get</code> 取正文，进上下文的是<b>待验证</b>的记忆',
        '回合结束落一条 <b>trace</b>：<code>.data/evolution/trace/*.json</code> 记 injected 与 steps',
      ])
      + '</div>'
      + '<div class="stats">'
      + stat(t.turns, '已落盘的轨迹（回合）', 'trace/*.json')
      + stat(t.avgInjected, '平均每轮注入的记忆条数', 'injected')
      + stat(t.avgSteps, '平均每轮工具步数', 'steps')
      + '</div>'
      + '<div class="card"><h3>注入块长这样（预算 200 字符）</h3>'
      + '<pre>MEMORY (matched, verify before relying): 标题A · 标题B · 标题C</pre>'
      + '<div class="note">省略太多时 header 会带 <b>, +N more</b>；单条标题截断在 <b>48</b> 字符——每条字符都是记忆拿不到的空间。</div></div>'
      + (sample
        ? '<div class="card"><h3>一条真实轨迹</h3>'
          + '<div class="note" style="margin-top:0">用户消息：<b>' + esc(sample.user) + '</b></div>'
          + '<pre style="margin-top:8px">injected ' + sample.injected + ' 条 · steps ' + sample.steps + '\n'
          + sample.keys.slice(0, 6).map((k) => '· ' + esc(k)).join('\n') + '</pre></div>'
        : '')
      + '<div class="card tight"><h3>三条硬规则</h3><div class="note">'
      + '① <b>只读</b>：构建 hint 不碰 <code>uses</code> / <code>confidence</code>——否则"越相关越被用、越被用越相关"，会自我强化。<br>'
      + '② <b>无题消息继承</b>：当前消息关键词 &lt; 2 个（"继续""把它改一下"）时，回看最近 <b>3</b> 条用户消息找话题。<br>'
      + '③ <b>可信度门槛</b>：<code>confidence &lt;= 2</code> 的条目根本不进 hint 候选池（<code>LOW_TRUST_CONFIDENCE</code>）。'
      + '</div></div>';
  }

  function panelStage1() {
    const kinds = EVO.kinds;
    const confOrder = ['2', '3', '4', '5'];
    const impOrder = ['2', '3', '4', '5'];
    const kindHex = (k) => (KIND[k] ? KIND[k].hex : 'var(--core)');
    return ''
      + '<h2>② 存储 · 三层作用域 + 一份 frontmatter</h2>'
      + '<div class="lead">一条记忆 = 一个 <em>.md</em> 文件，文件名就是 <em>key</em>；文件头是它的「身体指标」，正文只有一句话。存下来就要能被算分，否则召回时它等于不存在。</div>'
      + '<div class="stats">'
      + stat(EVO.n, 'evolution 条目', '磁盘 · 可信任分')
      + stat(REPO.n, 'repo 笔记', '文件型 · 无元数据')
      + stat(USER.n, 'user 偏好', '文件型 · 无元数据')
      + '</div>'
      + '<div class="card"><h3>四个作用域</h3><dl class="kv">'
      + '<dt>session</dt><dd><b>内存中</b>，随进程消失；重启即清空，只服务当前上下文。</dd>'
      + '<dt>user</dt><dd><b>跨项目偏好</b>（"我要你怎么跟我说话"）→ <code>.data/memory/user/</code></dd>'
      + '<dt>repo</dt><dd><b>项目约定与事实</b> → <code>.data/memory/repo/</code>（' + REPO.n + ' 条）</dd>'
      + '<dt>evolution</dt><dd><b>自进化的可算分记忆</b> → <code>.data/memory/evolution/</code>（' + EVO.n + ' 条）</dd>'
      + '</dl></div>'
      + '<div class="card"><h3>文件长这样</h3>'
      + '<div class="file">.data/memory/evolution/<b>&lt;key&gt;.md</b></div>'
      + '<pre style="margin-top:8px">---\n'
      + 'format_version: 2\nkey: agent-tools-location\n'
      + 'title: 工具层路径：src-tauri/src/tools/\nkind: location\ntags: []\n'
      + 'importance: 5\nconfidence: 3\ncontradictions: 0\nevidence: 1\nuses: 10\npinned: false\n'
      + 'source: verified\ncreated_at / updated_at / last_used_at: ISO 时间\n---\n\n'
      + '工具层在 src-tauri/src/tools/ …（正文一句话）</pre></div>'
      + '<div class="card"><h3>kind 分布 · ' + EVO.n + ' 条</h3><div class="bars">'
      + barsFrom(kinds, ['fact', 'recipe', 'location', 'pitfall'], kindHex, (k) => (KIND[k] ? KIND[k].label : k))
      + '</div><div class="note">四类记忆决定它被谁需要：<b>fact</b> 环境事实、<b>recipe</b> 可复用的做法、<b>location</b> 东西在哪、<b>pitfall</b> 踩过的坑。</div></div>'
      + '<div class="card"><h3>confidence 分布</h3><div class="bars">'
      + barsFrom(EVO.confidence || {}, confOrder, () => 'var(--core)', (k) => 'c' + k)
      + '</div><div class="note">普通重加 <b>+1</b>（证据计数）；被推翻过 <code>conflict</code> 的记录直接删掉、以 <b>c2</b> 重存。<b>c ≤ 2 不进 hint</b>，需先复核。</div></div>'
      + '<div class="card"><h3>importance 分布</h3><div class="bars">'
      + barsFrom(EVO.importance || {}, impOrder, () => 'var(--location)', (k) => 'imp ' + k)
      + '</div><div class="note">importance 5 或 <code>pinned</code> 的条目在预算裁剪里受保护；点阵里点越大 = importance 越高，越亮 = confidence 越高。</div></div>'
      + '<div class="card tight"><h3>账本上的数</h3><dl class="kv">'
      + '<dt>uses</dt><dd>累计被真正取用 <b>' + EVO.uses + '</b> 次</dd>'
      + '<dt>pinned</dt><dd><b>' + EVO.pinned + '</b> 条被钉住（永不淘汰）</dd>'
      + '<dt>source</dt><dd><b>' + EVO.auto + '</b> 条是维护回合自动写的（auto），其余是人/AI 亲验的（verified）</dd>'
      + '<dt>skills</dt><dd><b>' + skillsN + '</b> 个技能（consolidate 的归档目标）</dd>'
      + '</dl></div>';
  }

  function panelStage2() {
    return ''
      + '<h2>③ 召回 · 一行指针是怎么算出来的</h2>'
      + '<div class="lead">分词 → 双语别名桥 → 三级匹配 → 打分 → 排序 → <em>200 字符预算裁剪</em> → 单行注入。</div>'
      + '<div class="card tight"><h3>管道</h3>'
      + flow([
        '<b>分词</b>：jieba 切中文（丢掉单字）+ Snowball 词干英文 + 去停用词；两边用<b>同一个</b> tokenize，免得"什么算一个词"又打架',
        '<b>双语别名桥</b>：' + S.termGroups.length + ' 组 TERM_GROUPS 在<b>索引侧和查询侧都展开</b>——中文问"召回"也能撞到英文标题里的 recall',
        '<b>三级匹配</b>：key/title 命中 = tier 3，tags/aliases = 2，只有正文 = 1（正文命中要 <b>≥2 个</b>不同关键词才算证据）',
        '<b>打分</b>：<code>tier×12 + min(hits,4)×4 + phrase?8 + confidence</code>',
        '<b>预算裁剪</b>：逐条累加标题与 <code> · </code> 分隔符，和 header 一起塞进 <b>200 字符</b>；装不下的变成 <code>, +N more</code>',
      ]) + '</div>'
      + '<div class="card"><h3>试一个查询（在真实 ' + CANDIDATES.length + ' 条候选上复算）</h3>'
      + '<div class="chiprow" id="chips">'
      + ['记忆召回 中文提问 命中率', '技能 归档 记忆 进化', '构建 验证 命令 失败', '窗口 崩溃 日志 顺序', '轮次 结束 事件 顺序']
        .map((q) => '<button class="chip" data-q="' + esc(q) + '">' + esc(q) + '</button>').join('')
      + '</div>'
      + '<div id="qwrap"><input id="q" spellcheck="false" placeholder="输入一条消息…" value="记忆召回 中文提问 命中率" />'
      + '<button id="qbtn">复算</button></div>'
      + '<div id="recallOut"></div>'
      + '<div class="note">这是浏览器内的<b>近似复算</b>：没有 jieba / Snowball，中文按词表最长匹配 + 二元组兜底，英文用轻量词干；公式、层级、预算规则与 <code>hint.rs</code> 一致。</div>'
      + '</div>'
      + '<div class="card tight"><h3>为什么这样排</h3><div class="note">'
      + '命中<b>字段</b>才是主项（12），命中<b>词数</b>封顶在 4 个（再多的词不再是话题证据），<b>顺序短语</b>加分（8），'
      + '<b>可信度</b>只是最后的小项（confidence）—— 以前 confidence 排第一，结果一个只和正文撞了一个词的高可信条目，会把真正讲这条消息的条目挤出预算。'
      + '</div></div>';
  }

  function panelStage3() {
    const p = S.passes && S.passes[0];
    return ''
      + '<h2>④ 进化 · 一次「维护回合」做了什么</h2>'
      + '<div class="lead">进化不是"训练模型"，而是一次<em>带预算上限的自我整理</em>：它读自己的记忆库、调用自己的工具、把重复的合并、把没用的删掉、把成簇的知识压缩成一个技能，然后写一份审计。</div>'
      + '<div class="card"><h3>治理结构</h3><dl class="kv">'
      + '<dt>工具</dt><dd>只开放 <b>3</b> 个：<code>memory</code> · <code>file_actions</code> · <code>skill_merge</code>（其它一律硬拒）</dd>'
      + '<dt>天花板</dt><dd><b>100</b> 轮 / <b>300</b> 次工具调用 / <b>15 分钟</b>墙钟 / <b>8192</b> 完成 token；快用尽时强制 wrap-up 报告</dd>'
      + '<dt>每轮配额</dt><dd>adds <b>10→4</b> · deletes <b>40→15</b> · consolidations <b>10→4</b> · skill merges <b>10→4</b>（20 个 pass 线性退火到下限）+ <b>1</b> 个探索槽（<code>exploration: true</code>）</dd>'
      + '<dt>读是免费的</dt><dd><code>memory get/search/list</code>、<code>file_actions read</code> 不计配额</dd>'
      + '</dl></div>'
      + '<div class="card"><h3>信任校准（知识怎么"变硬"）</h3><dl class="kv">'
      + '<dt>plain re-add</dt><dd>同一 key 再写一次 = 确认 → <b>confidence +1</b>、evidence +1</dd>'
      + '<dt>conflict:true</dt><dd>现实结果推翻了它 → <b>删掉被推翻的记录</b>（连同同事实的所有副本），再以 <b>c2</b> 存一条新的</dd>'
      + '<dt>c ≤ 2</dt><dd>低信任 → 不进 hint 候选（<code>LOW_TRUST_CONFIDENCE = 2</code>），先复核</dd>'
      + '<dt>uses</dt><dd>被真正取用的次数；<b>hint 注入不算 uses</b>（避免自我强化）</dd>'
      + '</dl></div>'
      + '<div class="card"><h3>归档成技能</h3>'
      + flow([
        '<code>memory consolidate plan</code>：列出该合并的簇，先看清再动手',
        '<code>consolidate apply</code>：<b>先</b>把技能写进 <code>.data/skills/&lt;slug&gt;/skill.md</code>，<b>再</b>归档对应 keys',
        '技能带 <code>source-memory:</code> 头，记着"我压缩了哪些记忆"；被压缩的条目进 <code>evolution/archive/</code>',
        '下次需要细节：<code>use_skill</code> 读整份技能，而不是把几十条碎片塞进上下文',
      ])
      + '<div class="note">现在有 <b>' + skillsN + '</b> 个技能，其中 <b>'
      + (S.skills || []).filter((s) => s.archived > 0).length + '</b> 个是从记忆归档来的（带 source-memory）。</div></div>'
      + '<div class="card"><h3>诊断证据（它凭什么做决定）</h3><dl class="kv">'
      + '<dt>trace</dt><dd>每条 trajectory 记了 <b>injected</b>（当时在它眼前的记忆）与 <b>steps</b>——失败的回合能回溯到"是哪条记忆把它带歪的"</dd>'
      + '<dt>stale</dt><dd><b>14</b> 天没被改写、且没被引用的 auto 条目 = 候选删除</dd>'
      + '<dt>never-injected</dt><dd>被收集的轨迹 <b>≥10</b> 条后，从未进过 hint 的 auto 条目 = 死重</dd>'
      + '<dt>review_queue</dt><dd>没完成 / 失败 / 声明 <code>[goal:DONE]</code> 的回合排在库存最前面</dd>'
      + '</dl></div>'
      + (p
        ? '<div class="card"><h3>passes.jsonl · 审计行（真实）</h3><pre>' + esc(p.at) + '\n' + esc(p.detail) + '</pre>'
          + '<div class="note">模型写的报告是散文，<b>这一行才是计数</b>——pass 自己改不了它。</div></div>'
        : '')
      + '<div class="card tight"><h3>所以"进化"在做什么</h3><div class="note">'
      + '记忆被写 → 被 sed 到 hint → 被取用（uses+）→ 反复确认（confidence↑）或被打脸（conflict→删+重存）→ 成簇的进技能、'
      + '没人用的被删。两个闭环：<b>数据回环</b>（trace/passes 是下一轮的输入）与<b>知识回环</b>（记忆 ↔ 技能 ↔ 规则文档）。'
      + '</div></div>';
  }

  // ───────────────────────────── 面板渲染 & 召回交互 ─────────────────────────────
  const panel = $('#panel');
  function renderPanel() {
    if (stage === 0) panel.innerHTML = panelStage0();
    else if (stage === 1) panel.innerHTML = panelStage1();
    else if (stage === 2) { panel.innerHTML = panelStage2(); wireRecall(); if (lastRecall) renderRecall(lastRecall); else runDefaultRecall(); }
    else panel.innerHTML = panelStage3();
    panel.scrollTop = 0;
  }

  function runDefaultRecall() {
    const q = $('#q') ? $('#q').value : '记忆召回 中文提问 命中率';
    doRecall(q);
  }

  function doRecall(q) {
    const res = runRecall(q);
    lastRecall = res;
    paintRecall(res);
    renderRecall(res);
  }

  function renderRecall(res) {
    const out = $('#recallOut');
    if (!out) return;
    // 词表
    const aliasSet = new Set();
    res.kwArr.forEach((t) => {
      const al = ALIAS.get(t);
      if (al) al.forEach((a) => aliasSet.add(a));
    });
    const toks = res.kwArr.map((t) => {
      const cls = res.kw.has(t) ? 'tok hot' : 'tok';
      return '<span class="' + cls + '">' + esc(t) + '</span>';
    }).join('');
    const aliasToks = Array.from(aliasSet).slice(0, 10).map((t) => '<span class="tok alias">' + esc(t) + '</span>').join('');

    const rows = res.matches.slice(0, 8).map((m) => {
      const br = m.tier * 12 + '/' + Math.min(m.hits, 4) * 4 + '/' + (m.phrase ? 8 : 0) + '/' + m.c.confidence;
      const color = (KIND[m.c.kind] || KIND.fact).hex;
      return '<tr>'
        + '<td class="n">' + m.score + '</td>'
        + '<td><span class="tier t' + m.tier + '">t' + m.tier + '</span></td>'
        + '<td class="t"><span style="color:' + color + '">◆</span> ' + esc(m.title)
        + '<div style="font:10px/1.4 var(--mono);color:var(--faint);margin-top:2px">' + esc(m.c.scope) + ' · ' + esc(m.c.key) + '</div></td>'
        + '<td class="n" style="font-size:10px;color:var(--faint)">' + br + '</td>'
        + '</tr>';
    }).join('');

    const h = res.hint;
    const hintBlock = h
      ? '<div class="hintbox"><div class="line">' + esc(h.text) + '</div>'
        + '<div class="meta">放进 ' + h.placed + ' 条 · 省略 ' + h.omitted + ' 条 · 共 ' + h.chars + ' / ' + BUDGET + ' 字符</div></div>'
      : '<div class="hintbox"><div class="line" style="color:var(--faint)">（没有任何候选过关：tier 1 的正文命中要 ≥2 个不同关键词）</div></div>';

    out.innerHTML = ''
      + '<div style="margin-top:10px"><span class="note" style="margin:0">关键词（≤' + MAXKW + '）：</span>'
      + '<div style="margin-top:5px">' + (toks || '<span class="note">（无）</span>') + '</div>'
      + (aliasToks ? '<div style="margin-top:3px"><span class="note" style="margin:0">别名展开（双语桥）：</span> ' + aliasToks + '</div>' : '')
      + '</div>'
      + '<div class="note" style="margin-top:8px">候选池 ' + res.candidates + ' 条（本轮先排除了 ' + res.droppedLowTrust + ' 条 c≤2 的低信任条目）→ 命中 <b>' + res.matches.length + '</b> 条</div>'
      + (rows ? '<table class="rank" style="margin-top:8px"><thead><tr>'
        + '<th style="width:34px;text-align:right">分</th><th style="width:34px">层</th><th>标题</th><th style="width:64px;text-align:right">t/h/p/c</th>'
        + '</tr></thead><tbody>' + rows + '</tbody></table>'
        : '<div class="note">没有命中任何条目。</div>')
      + '<div style="margin-top:10px">' + hintBlock + '</div>';

    // chips 高亮
    document.querySelectorAll('#chips .chip').forEach((b) => {
      b.classList.toggle('matched', b.dataset.q === res.query);
    });
  }

  function wireRecall() {
    const input = $('#q');
    const btn = $('#qbtn');
    if (input) {
      input.addEventListener('keydown', (e) => { if (e.key === 'Enter') doRecall(input.value); });
      input.addEventListener('focus', () => { tourStop(); });
    }
    if (btn) btn.addEventListener('click', () => doRecall(input ? input.value : ''));
    document.querySelectorAll('#chips .chip').forEach((b) => {
      b.addEventListener('click', () => {
        if (input) input.value = b.dataset.q;
        doRecall(b.dataset.q);
      });
    });
  }

  // ───────────────────────────── 自动巡演 ─────────────────────────────
  let tourTimer2 = null;
  function tourStart() {
    tourStop();
    $('#tour').classList.add('live');
    $('#tour').textContent = '■ 停止巡演';
    tourTimer2 = setInterval(() => {
      setStage((stage + 1) % 4);
    }, 9000);
  }
  function tourStop() {
    if (tourTimer2) clearInterval(tourTimer2);
    tourTimer2 = null;
    const b = $('#tour');
    if (b) { b.classList.remove('live'); b.textContent = '▶ 自动巡演'; }
  }

  document.querySelectorAll('#stages button[data-stage]').forEach((b) => {
    b.addEventListener('click', () => { tourStop(); setStage(Number(b.dataset.stage)); });
  });
  $('#tour').addEventListener('click', () => { if (tourTimer2) tourStop(); else tourStart(); });
  window.addEventListener('keydown', (e) => {
    if (e.target && /INPUT|TEXTAREA/.test(e.target.tagName)) return;
    if (e.key >= '1' && e.key <= '4') { tourStop(); setStage(Number(e.key) - 1); }
    else if (e.key === ' ') { e.preventDefault(); if (tourTimer2) tourStop(); else tourStart(); }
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
  $('#stamp').innerHTML = 'store.js 生成于 <b>' + d.getFullYear() + '-' + pad2(d.getMonth() + 1) + '-' + pad2(d.getDate())
    + ' ' + pad2(d.getHours()) + ':' + pad2(d.getMinutes()) + '</b> · '
    + 'evolution <b>' + EVO.n + '</b> · repo <b>' + REPO.n + '</b> · user <b>' + USER.n + '</b> · '
    + 'term groups <b>' + S.termGroups.length + '</b> · traces <b>' + S.traces.turns + '</b>';

  // ───────────────────────────── 主循环 ─────────────────────────────
  let lastT = 0;
  const startT = performance.now();

  function frame() {
    const now = performance.now();
    const dt = Math.min(0.05, (now - lastT) / 1000 || 0.016);
    lastT = now;
    const t = (now - startT) / 1000;

    // 相机：缓动到目标 + 极慢自转
    if (!dragging) goal.theta += dt * 0.045;
    const k = Math.min(1, dt * 3.2);
    cam.r += (goal.r - cam.r) * k;
    cam.phi += (goal.phi - cam.phi) * k;
    cam.theta += (goal.theta - cam.theta) * k;
    const ct = Math.cos(cam.phi), st = Math.sin(cam.phi);
    camera.position.set(cam.r * st * Math.cos(cam.theta), cam.r * ct, cam.r * st * Math.sin(cam.theta));
    camera.lookAt(0, 0, 0);

    // 核心
    core.rotation.y += dt * 0.25;
    core.rotation.x += dt * 0.12;
    const pulse = 0.42 + 0.22 * Math.sin(t * 1.5);
    core.material.opacity = 0.42 + 0.16 * Math.sin(t * 1.5);
    coreGlow.material.opacity = pulse;
    coreGlow.scale.setScalar(15 + 2.5 * Math.sin(t * 1.5));
    hintRing.rotation.z += dt * 0.1;

    // ④ 维护环
    if (stage === 3) {
      sweepAngle += dt * 0.55;
      sweepDot.position.set(Math.cos(sweepAngle) * 31, 0, Math.sin(sweepAngle) * 31);
      sweepDot.material.opacity = 0.75 + 0.2 * Math.sin(t * 4);
    }
    // 技能体
    skillGroup.children.forEach((m) => {
      m.rotation.y += dt * m.userData.spin;
      m.rotation.x += dt * m.userData.spin * 0.6;
      m.material.opacity = 0.5 + 0.22 * Math.sin(t * 1.3 + m.position.x);
    });

    // 点阵属性
    const moved = stepEffects(now);
    for (let i = 0; i < COUNT; i++) {
      const n = NODES[i];
      n.pulse += (n.pulseTarget - n.pulse) * Math.min(1, dt * 5);
      n.pulseTarget *= (1 - Math.min(1, dt * 0.9));
      gAlpha[i] = n.alpha * n.stageDim * n.recallDim * n.effectAlpha * n.vis;
      gPulse[i] = n.pulse;
      if (n.moving) {
        gPos[i * 3] = n.p[0]; gPos[i * 3 + 1] = n.p[1]; gPos[i * 3 + 2] = n.p[2];
      }
      gCol[i * 3] = n.col[0]; gCol[i * 3 + 1] = n.col[1]; gCol[i * 3 + 2] = n.col[2];
    }
    geo.attributes.aAlpha.needsUpdate = true;
    geo.attributes.aPulse.needsUpdate = true;
    geo.attributes.aColor.needsUpdate = true;
    if (moved) geo.attributes.position.needsUpdate = true;
    pointMat.uniforms.uTime.value = t;

    // 标签朝相机（Sprite 自动），只做轻微浮动
    labels.forEach((l, i) => {
      l.sprite.position.y = l.base[1] + Math.sin(t * 0.7 + i) * 0.35;
    });

    // 光束微闪
    if (beamGeo.drawRange.count > 0) {
      beamMat.opacity = 0.3 + 0.18 * Math.sin(t * 2.4);
    }

    updateTip();
    renderer.render(scene, camera);
    requestAnimationFrame(frame);
  }

  // 初始
  setStage(0);
  applyStageVisuals();
  requestAnimationFrame(frame);

  // 预热：让第一次进入③时不必卡在分词上
  setTimeout(() => {
    try { runRecall('记忆召回 中文提问 命中率'); } catch (_) {}
  }, 600);
})();
