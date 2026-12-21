/* Rustmas winter-night scene for the redesign mockups.
 * A real-time port of the poster's procedural spruce (whorls of drooping branches,
 * twigs, needles, snow on the upper side) with string lights on the outer branches,
 * in front of the early poster drafts' background: starry sky, distant bokeh, snowy ground.
 * window.RustmasScene.mount(canvas, opts) -> controller
 */
(function () {
  'use strict';
  var TAU = Math.PI * 2;

  function rng(seed) {
    var s = seed >>> 0;
    return function () {
      s += 0x6D2B79F5;
      var t = s;
      t = Math.imul(t ^ (t >>> 15), t | 1);
      t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }

  function hsv(h, s, v) {
    h = h - Math.floor(h);
    var c = v * s, x = c * (1 - Math.abs((h * 6) % 2 - 1)), m = v - c, r, g, b;
    var i = Math.floor(h * 6) % 6;
    if (i === 0) { r = c; g = x; b = 0; } else if (i === 1) { r = x; g = c; b = 0; }
    else if (i === 2) { r = 0; g = c; b = x; } else if (i === 3) { r = 0; g = x; b = c; }
    else if (i === 4) { r = x; g = 0; b = c; } else { r = c; g = 0; b = x; }
    return [r + m, g + m, b + m];
  }

  function hexToRgb(hex) {
    var n = parseInt(String(hex || '#ffb46b').replace('#', ''), 16);
    return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
  }

  function Renv(y) { return 0.335 * Math.pow(Math.max(0, Math.min(1, (1 - y) / 0.95)), 0.92); }

  // ------------------------------------------------------------ tree geometry
  function buildTree(density) {
    var R = rng(20261222);
    var gauss = function () { return Math.sqrt(-2 * Math.log(R() + 1e-9)) * Math.cos(TAU * R()); };
    var needles = [];   // flat: x,y,z, dx,dy,dz, shadeIndex
    var wood = [];      // segments: x0,y0,z0,x1,y1,z1,width
    var lights = [];

    function addNeedles(px, py, pz, tx, ty, tz, tip, count, snowy) {
      for (var k = 0; k < count; k++) {
        var rx = gauss(), ry = gauss(), rz = gauss();
        var d = rx * tx + ry * ty + rz * tz;
        rx -= tx * d; ry -= ty * d; rz -= tz * d;
        var rl = Math.hypot(rx, ry, rz) || 1;
        var dx = tx * 0.6 + rx / rl + 0, dy = ty * 0.6 + ry / rl + 0.3, dz = tz * 0.6 + rz / rl;
        var dl = Math.hypot(dx, dy, dz);
        var len = (0.017 + R() * 0.011) * (0.85 + 0.3 * (1 - py));
        dx = dx / dl * len; dy = dy / dl * len - len * 0.12; dz = dz / dl * len;
        var rad = Math.hypot(px, pz), env = Renv(py) + 0.02;
        var ao = 0.06 + 0.94 * Math.pow(Math.min(1, rad / env * 1.08), 2.6);
        var lam = Math.max(0, (px * -0.45 + 0.55 * 1 + pz * 0.75) / (rad + 1));
        var shade = ao * (0.45 + 0.55 * lam) * (0.7 + 0.6 * R()) + tip * 0.35 * ao;
        var bucket = Math.max(0, Math.min(6, Math.floor(shade * 6)));
        if (snowy && dy > 0.004 && R() < 0.13) bucket = 7;
        needles.push(px, py, pz, dx, dy, dz, bucket);
      }
    }

    function polyline(sx, sy, sz, d0x, d0y, d0z, length, n, droop, curl, wobble) {
      var dl = Math.hypot(d0x, d0y, d0z); d0x /= dl; d0y /= dl; d0z /= dl;
      var six = d0z, siz = -d0x, sl = Math.hypot(six, siz) || 1; six /= sl; siz /= sl;
      var ph0 = R() * 6.28, ph1 = R() * 6.28, pts = [];
      for (var i = 0; i < n; i++) {
        var s = i / (n - 1);
        var w0 = wobble * length * Math.sin(s * 7 + ph0) * s, w1 = wobble * length * Math.sin(s * 5 + ph1) * s;
        pts.push([
          sx + d0x * s * length + six * (curl * length * s * s + w0),
          sy + d0y * s * length - droop * length * s * s + w1,
          sz + d0z * s * length + siz * (curl * length * s * s + w0)
        ]);
      }
      return pts;
    }

    var levels = [], y = 0.055;
    while (y < 0.975) { levels.push(y); y += (0.017 + R() * 0.009) * (1 - 0.35 * y) * 1.25; }

    levels.forEach(function (y0) {
      var rel = (y0 - 0.05) / 0.93;
      var nb = rel > 0.8 ? 3 + Math.floor(R() * 3) : 5 + Math.floor(R() * 4);
      var th0 = R() * TAU;
      for (var k = 0; k < nb; k++) {
        var th = th0 + TAU * k / nb + gauss() * 0.25;
        var L = Renv(y0) * (0.72 + R() * 0.43) + 0.012;
        var elev = (rel < 0.5 ? 0.05 + rel * 0.4 : 0.25 + (rel - 0.5)) + gauss() * 0.08;
        var hx = Math.sin(th), hz = Math.cos(th);
        var dx = hx * Math.cos(elev), dy = Math.sin(elev), dz = hz * Math.cos(elev);
        var droop = (0.32 - 0.2 * rel) * (0.7 + R() * 0.6);
        var n = Math.max(6, Math.floor(L * 40));
        var bp = polyline(0, y0, 0, dx, dy, dz, L, n, droop, gauss() * 0.12, 0.03);
        for (var i = 0; i < n - 1; i++) {
          var a = bp[i], b = bp[i + 1];
          wood.push(a[0], a[1], a[2], b[0], b[1], b[2], 0.006 * (1 - i / n) + 0.002);
        }
        var snowyBranch = rel < 0.75 && R() < 0.55;
        // twigs, each carrying a cluster of needles
        var nt = Math.floor((5 + 22 * L / 0.33) * density);
        for (var j = 0; j < nt; j++) {
          var s = 0.18 + R() * 0.8, ii = Math.min(n - 2, Math.floor(s * (n - 1)));
          var p = bp[ii], q = bp[ii + 1];
          var tx = q[0] - p[0], ty = q[1] - p[1], tz = q[2] - p[2], tl = Math.hypot(tx, ty, tz) || 1;
          tx /= tl; ty /= tl; tz /= tl;
          var sx = tz, sz = -tx, sl = Math.hypot(sx, sz) || 1; sx /= sl; sz /= sl;
          var sgn = j % 2 ? 1 : -1, ang = (40 + R() * 22) * Math.PI / 180;
          var twl = Math.min(0.11, 0.42 * L * Math.pow(1 - s, 0.6) * (0.6 + R() * 0.6) + 0.02);
          var tp = polyline(p[0], p[1], p[2],
            tx * Math.cos(ang) + sgn * sx * Math.sin(ang), ty * Math.cos(ang) + 0.05 + R() * 0.2, tz * Math.cos(ang) + sgn * sz * Math.sin(ang),
            twl, 4, 0.15 + R() * 0.25, 0, 0.05);
          for (var m = 0; m < 3; m++) {
            var u = tp[m], v = tp[m + 1];
            var ux = v[0] - u[0], uy = v[1] - u[1], uz = v[2] - u[2], ul = Math.hypot(ux, uy, uz) || 1;
            var cnt = Math.round(ul * 520 * density) + 1;
            for (var c = 0; c < cnt; c++) {
              var f = R();
              addNeedles(u[0] + ux * f, u[1] + uy * f, u[2] + uz * f, ux / ul, uy / ul, uz / ul,
                (m + f) / 3 * s, 1, snowyBranch && s > 0.45);
            }
          }
        }
        // needles straight on the branch
        for (var i2 = Math.floor(n / 3); i2 < n - 1; i2++) {
          var a2 = bp[i2], b2 = bp[i2 + 1];
          var bx = b2[0] - a2[0], by = b2[1] - a2[1], bz = b2[2] - a2[2], bl = Math.hypot(bx, by, bz) || 1;
          var cnt2 = Math.round(bl * 300 * density) + 1;
          for (var c2 = 0; c2 < cnt2; c2++) {
            var f2 = R();
            addNeedles(a2[0] + bx * f2, a2[1] + by * f2, a2[2] + bz * f2, bx / bl, by / bl, bz / bl, 0.5 * i2 / n, 1, snowyBranch);
          }
        }
        // string lights along the outer part of the branch
        var nl = Math.round((3.2 * L / 0.33 + 0.4) * (0.7 + R() * 0.6));
        for (var l = 0; l < nl; l++) {
          var s3 = 0.4 + R() * 0.62, i3 = Math.min(n - 1, Math.floor(s3 * (n - 1)));
          var lp = [bp[i3][0] + gauss() * 0.012, bp[i3][1] + gauss() * 0.012 + 0.008, bp[i3][2] + gauss() * 0.012];
          if (lp[1] < 0.985 && Math.hypot(lp[0], lp[2]) > 0.25 * Renv(lp[1])) lights.push(lp);
        }
      }
    });
    // leader
    var leader = polyline(0, 0.93, 0, 0.01, 1, 0.02, 0.085, 6, 0, 0, 0.02);
    for (var i4 = 0; i4 < 5; i4++) {
      var a4 = leader[i4], b4 = leader[i4 + 1];
      for (var c4 = 0; c4 < 14 * density + 3; c4++) addNeedles(a4[0], a4[1] + (b4[1] - a4[1]) * R(), a4[2], 0, 1, 0, 0.8, 1, false);
    }
    // trunk
    for (var t = 0; t < 10; t++) wood.push(0, -0.04 + t * 0.06, 0, 0, 0.02 + t * 0.06, 0, 0.022 * (1 - t * 0.06 / 0.75) + 0.003);
    // the points file spans -1..1 in height: keep the same derived values the animations use
    var L2 = lights.map(function (p, i) {
      return { x: p[0], y: p[1], z: p[2], h: 2 * p[1] - 1, a: Math.atan2(p[0], p[2]), i: i, seed: R() };
    });
    return { needles: new Float32Array(needles), wood: new Float32Array(wood), lights: L2 };
  }

  // ------------------------------------------------------------ animations (colour per light)
  var FIRE = [[0, 0, 0], [0.35, 0.02, 0], [0.85, 0.15, 0], [1, 0.45, 0.02], [1, 0.8, 0.2], [1, 0.95, 0.7]];
  function firePal(v) {
    v = Math.max(0, Math.min(0.999, v)) * (FIRE.length - 1);
    var i = Math.floor(v), f = v - i, a = FIRE[i], b = FIRE[i + 1];
    return [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f];
  }
  var CLASSIC = [[1, 0.12, 0.08], [0.1, 0.9, 0.25], [0.15, 0.35, 1], [1, 0.7, 0.15], [1, 0.62, 0.3]];

  function colorFor(anim, L, t, p) {
    var tw = p.twist == null ? 1 : p.twist;
    switch (anim) {
      case 'off': return [0, 0, 0];
      case 'rainbow_spiral': return hsv((L.a / Math.PI + t + L.h * tw) / 2, 1, 1);
      case 'rainbow_waterfall': return hsv(L.h * 0.5 * tw - t * 0.5, 1, 1);
      case 'rainbow_cylinder': return hsv(L.a / TAU + t * 0.5, 1, 1);
      case 'rainbow_sphere': return hsv(Math.hypot(L.x, L.y - 0.5, L.z) * 1.6 - t * 0.6, 1, 1);
      case 'rainbow_halves': return hsv((L.x > 0 ? 0 : 0.5) + t * 0.3 + L.h * 0.1, 1, 1);
      case 'barber_pole': {
        var s = (L.a / TAU + L.h * 1.5 * tw - t * 0.7); s -= Math.floor(s);
        return s < 0.5 ? [1, 0.08, 0.06] : [1, 0.92, 0.85];
      }
      case 'single_color': return hexToRgb(p.color);
      case 'classic': {
        var c = CLASSIC[L.i % (p.palette === 'warm' ? 1 : 5) + (p.palette === 'warm' ? 4 : 0)];
        var tk = 0.55 + 0.45 * Math.sin(t * 9 * (0.5 + L.seed) + L.seed * 50);
        var k = 1 - (p.twinkle == null ? 0.5 : p.twinkle) * (1 - tk);
        return [c[0] * k, c[1] * k, c[2] * k];
      }
      case 'doom_fire': case 'particle_fire': {
        var n = Math.sin(L.a * 3 + t * 5) * 0.5 + Math.sin(L.a * 7 - t * 8 + L.seed * 9) * 0.35 + Math.sin(t * 13 + L.seed * 40) * 0.2;
        return firePal((1 - L.y) * 1.25 * (p.height == null ? 1 : p.height) - 0.25 + n * 0.22);
      }
      case 'moon': {
        var m = 0.55 + 0.45 * Math.sin(L.x * 9 + L.z * 7 + t * 2 + L.seed * 6);
        return [0.55 * m + 0.2, 0.65 * m + 0.2, 0.9 * m + 0.1];
      }
      case 'heartbeat': {
        var ph = (t * 1.2) % 1, b = Math.exp(-Math.pow((ph - 0.1) * 18, 2)) + 0.7 * Math.exp(-Math.pow((ph - 0.3) * 18, 2));
        return [b * 1 + 0.05, b * 0.05, b * 0.12 + 0.02];
      }
      case 'test_indexing': return (L.i % 50 === Math.floor(t * 12) % 50) ? [1, 1, 1] : [0.03, 0.03, 0.05];
      default: {
        var hh = 0; for (var q = 0; q < anim.length; q++) hh = (hh * 31 + anim.charCodeAt(q)) % 997;
        var w = 0.5 + 0.5 * Math.sin(L.h * 6 - t * 4 + hh);
        return hsv(hh / 997 + L.h * 0.15, 0.85, 0.25 + 0.75 * w);
      }
    }
  }

  // ------------------------------------------------------------ background
  function paintSky(ctx, W, H, groundY, dpr) {
    var R = rng(11);
    var g = ctx.createLinearGradient(0, 0, 0, H);
    g.addColorStop(0, '#03061a'); g.addColorStop(0.55, '#0b1438');
    g.addColorStop(Math.min(0.98, groundY / H), '#1c2a5e'); g.addColorStop(1, '#1c2a5e');
    ctx.fillStyle = g; ctx.fillRect(0, 0, W, H);
    // stars
    var n = Math.round(W * H / (2600 * dpr * dpr));
    for (var i = 0; i < n; i++) {
      var x = R() * W, y = Math.pow(R(), 1.3) * groundY * 0.95, r = (R() < 0.08 ? 1.3 : 0.6) * dpr * (0.6 + R() * 0.6);
      ctx.globalAlpha = 0.25 + R() * 0.65; ctx.fillStyle = R() < 0.15 ? '#ffe7b8' : '#dfe8ff';
      ctx.beginPath(); ctx.arc(x, y, r, 0, TAU); ctx.fill();
    }
    // a few bright four-point stars
    for (var s = 0; s < 6; s++) {
      var sx = R() * W, sy = R() * groundY * 0.55, len = (5 + R() * 6) * dpr;
      ctx.globalAlpha = 0.75; ctx.strokeStyle = '#ffe9c2'; ctx.lineWidth = 1 * dpr;
      ctx.beginPath(); ctx.moveTo(sx - len, sy); ctx.lineTo(sx + len, sy); ctx.moveTo(sx, sy - len); ctx.lineTo(sx, sy + len); ctx.stroke();
    }
    ctx.globalAlpha = 1;
    // bokeh: distant market lights around the horizon
    var warm = ['255,190,90', '255,150,70', '255,220,140', '255,110,90', '120,170,255', '200,120,255'];
    ctx.save(); ctx.filter = 'blur(' + (3 * dpr) + 'px)';
    for (var b = 0; b < 70; b++) {
      var bx = R() * W, by = R() < 0.75 ? groundY - Math.abs(R() + R() - 1) * 0.16 * H : groundY - R() * 0.45 * H;
      var br = (8 + R() * 26) * dpr * Math.min(1.3, W / (1400 * dpr) + 0.4);
      ctx.fillStyle = 'rgba(' + warm[Math.floor(R() * warm.length)] + ',' + (0.12 + R() * 0.28).toFixed(2) + ')';
      ctx.beginPath(); ctx.arc(bx, by, br, 0, TAU); ctx.fill();
    }
    ctx.restore();
    // warm horizon haze
    var hz = ctx.createRadialGradient(W / 2, groundY, 0, W / 2, groundY, W * 0.7);
    hz.addColorStop(0, 'rgba(90,60,40,0.35)'); hz.addColorStop(1, 'rgba(90,60,40,0)');
    ctx.fillStyle = hz; ctx.fillRect(0, 0, W, H);
  }

  function groundPath(ctx, W, H, gy) {
    ctx.beginPath(); ctx.moveTo(0, gy + 6);
    for (var x = 0; x <= W; x += W / 60) {
      var u = x / W;
      ctx.lineTo(x, gy + Math.sin(u * 11) * H * 0.008 + Math.sin(u * 27 + 1) * H * 0.004 + Math.pow(u - 0.5, 2) * H * 0.05);
    }
    ctx.lineTo(W, H); ctx.lineTo(0, H); ctx.closePath();
  }

  // ------------------------------------------------------------ mount
  function mount(canvas, opts) {
    opts = opts || {};
    var reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)');
    var ctx = canvas.getContext('2d');
    var dprMax = opts.dprMax || 1.5;
    var tree = null, density = opts.density || 1;
    var state = {
      anim: opts.animation || 'rainbow_spiral', params: opts.params || {},
      yaw: 0.35, pitch: 0.12, zoom: 1, tYaw: null, auto: opts.autoRotate !== false,
      t: 0, last: 0, running: false, visible: true, focus: opts.focus || { cx: 0.5, cy: 0.5, h: 0.7 }
    };
    var stats = { draw: 0, needles: 0, lights: 0 };
    var W = 0, H = 0, dpr = 1, sky = null, flakes = [], sprites = {}, raf = 0;

    function sprite(r, g, b) {
      var key = (r * 15 | 0) + ',' + (g * 15 | 0) + ',' + (b * 15 | 0);
      if (sprites[key]) return sprites[key];
      var c = document.createElement('canvas'); c.width = c.height = 64;
      var x = c.getContext('2d'), gr = x.createRadialGradient(32, 32, 0, 32, 32, 32);
      var R = Math.round(r * 255), G = Math.round(g * 255), B = Math.round(b * 255);
      gr.addColorStop(0, 'rgba(' + Math.round(R * 0.4 + 153) + ',' + Math.round(G * 0.4 + 153) + ',' + Math.round(B * 0.4 + 153) + ',1)');
      gr.addColorStop(0.09, 'rgba(' + Math.round(R * 0.7 + 76) + ',' + Math.round(G * 0.7 + 76) + ',' + Math.round(B * 0.7 + 76) + ',1)');
      gr.addColorStop(0.16, 'rgba(' + R + ',' + G + ',' + B + ',0.85)');
      gr.addColorStop(0.3, 'rgba(' + R + ',' + G + ',' + B + ',0.22)');
      gr.addColorStop(0.6, 'rgba(' + R + ',' + G + ',' + B + ',0.06)');
      gr.addColorStop(1, 'rgba(' + R + ',' + G + ',' + B + ',0)');
      x.fillStyle = gr; x.fillRect(0, 0, 64, 64);
      sprites[key] = c; return c;
    }

    function resize() {
      var rect = canvas.getBoundingClientRect();
      if (!rect.width || !rect.height) return false;
      dpr = Math.min(dprMax, window.devicePixelRatio || 1);
      var w = Math.round(rect.width * dpr), h = Math.round(rect.height * dpr);
      if (w === W && h === H && sky) return true;
      W = canvas.width = w; H = canvas.height = h;
      if (!tree) { var tb = performance.now(); tree = buildTree(density * Math.min(1, Math.max(0.45, rect.height / 900))); stats.build = performance.now() - tb; stats.needles = tree.needles.length / 7; stats.lights = tree.lights.length; }
      sky = document.createElement('canvas'); sky.width = W; sky.height = H;
      paintSky(sky.getContext('2d'), W, H, groundY(), dpr);
      var R = rng(5); flakes = [];
      var nf = Math.round(W * H / (9000 * dpr * dpr));
      for (var i = 0; i < nf; i++) flakes.push({ x: R() * W, y: R() * H, r: (0.6 + Math.pow(R(), 3) * 2.4) * dpr, s: 0.3 + R() * 0.7, p: R() * TAU });
      return true;
    }

    function cam() {
      var F = state.focus, treeH = F.h * H * state.zoom, D = 3.4;
      return { D: D, f: treeH * D, cx: F.cx * W, cy: F.cy * H, cyw: Math.sin(state.yaw), cyc: Math.cos(state.yaw), sp: Math.sin(state.pitch), cp: Math.cos(state.pitch) };
    }
    function groundY() { var F = state.focus; return F.cy * H + F.h * H * 0.5 * Math.min(1.25, state.zoom) + 0.012 * H; }

    var out = new Float32Array(3);
    function proj(c, x, y, z) {
      var xr = x * c.cyc - z * c.cyw, zr = x * c.cyw + z * c.cyc, yy = y - 0.5;
      var yr = yy * c.cp - zr * c.sp, zz = yy * c.sp + zr * c.cp;
      var zc = c.D - zz;
      out[0] = c.cx + c.f * xr / zc; out[1] = c.cy - c.f * yr / zc; out[2] = zz;
      return out;
    }

    var SHADES = [];
    (function () {
      for (var i = 0; i < 7; i++) {
        var k = (i + 0.5) / 7, kk = 0.3 + 1.1 * k * k;
        SHADES.push('rgb(' + Math.round((10 + 30 * k) * kk + 3) + ',' + Math.round((30 + 70 * k) * kk + 6) + ',' + Math.round((22 + 30 * k) * kk + 10) + ')');
      }
      SHADES.push('rgb(176,192,222)');
    })();
    var SLABS = 10;

    function draw() {
      if (!W || !tree) return;
      var c = cam(), p = state.params, bright = p.brightness == null ? 1 : p.brightness;
      ctx.globalCompositeOperation = 'source-over';
      ctx.drawImage(sky, 0, 0);
      // light colours this frame
      var L = tree.lights, cols = new Array(L.length), avg = [0, 0, 0];
      for (var i = 0; i < L.length; i++) {
        var col = colorFor(state.anim, L[i], state.t, p);
        col = [col[0] * bright, col[1] * bright, col[2] * bright];
        cols[i] = col; avg[0] += col[0]; avg[1] += col[1]; avg[2] += col[2];
      }
      avg = avg.map(function (v) { return v / Math.max(1, L.length); });
      // snowy ground with a pool of the tree's light
      var gy = groundY();
      var sg = ctx.createLinearGradient(0, gy - 10, 0, H);
      sg.addColorStop(0, '#a9b8de'); sg.addColorStop(0.18, '#6b7aa8'); sg.addColorStop(1, '#1a2146');
      ctx.fillStyle = sg; groundPath(ctx, W, H, gy); ctx.fill();
      var pool = ctx.createRadialGradient(c.cx, gy + H * 0.03, 0, c.cx, gy + H * 0.03, H * 0.42 * state.zoom);
      var ar = Math.round(Math.min(1, avg[0] * 1.6) * 255), ag = Math.round(Math.min(1, avg[1] * 1.6) * 255), ab = Math.round(Math.min(1, avg[2] * 1.6) * 255);
      pool.addColorStop(0, 'rgba(' + ar + ',' + ag + ',' + ab + ',0.55)'); pool.addColorStop(1, 'rgba(' + ar + ',' + ag + ',' + ab + ',0)');
      ctx.save(); ctx.globalCompositeOperation = 'lighter'; ctx.transform(1, 0, 0, 0.32, 0, (gy + H * 0.03) * 0.68);
      ctx.fillStyle = pool; ctx.fillRect(0, 0, W, H * 4); ctx.restore();
      // halo behind the tree
      var hal = ctx.createRadialGradient(c.cx, c.cy, 0, c.cx, c.cy, H * 0.55 * state.zoom);
      hal.addColorStop(0, 'rgba(' + ar + ',' + ag + ',' + ab + ',0.16)'); hal.addColorStop(1, 'rgba(' + ar + ',' + ag + ',' + ab + ',0)');
      ctx.globalCompositeOperation = 'lighter'; ctx.fillStyle = hal; ctx.fillRect(0, 0, W, H);
      ctx.globalCompositeOperation = 'source-over';

      // project everything into depth slabs
      var slabs = [];
      for (var s = 0; s < SLABS; s++) slabs.push({ wood: [], needles: [[], [], [], [], [], [], [], []], lights: [] });
      var zmin = -0.42, zr = 0.84;
      function slabOf(z) { return Math.max(0, Math.min(SLABS - 1, Math.floor((z - zmin) / zr * SLABS))); }
      var wd = tree.wood;
      for (var w = 0; w < wd.length; w += 7) {
        var a = proj(c, wd[w], wd[w + 1], wd[w + 2]), ax = a[0], ay = a[1], az = a[2];
        var b = proj(c, wd[w + 3], wd[w + 4], wd[w + 5]);
        slabs[slabOf((az + b[2]) / 2)].wood.push(ax, ay, b[0], b[1], wd[w + 6]);
      }
      var nd = tree.needles;
      for (var n = 0; n < nd.length; n += 7) {
        var q = proj(c, nd[n], nd[n + 1], nd[n + 2]), qx = q[0], qy = q[1], qz = q[2];
        var e = proj(c, nd[n] + nd[n + 3], nd[n + 1] + nd[n + 4], nd[n + 2] + nd[n + 5]);
        // light from the camera side: needles facing us are brighter
        var bucket = nd[n + 6];
        if (bucket < 7) bucket = Math.max(0, Math.min(6, bucket + (qz > 0.12 ? 1 : qz < -0.12 ? -2 : 0)));
        slabs[slabOf(qz)].needles[bucket].push(qx, qy, e[0], e[1]);
      }
      for (var l = 0; l < L.length; l++) {
        var lp = proj(c, L[l].x, L[l].y, L[l].z);
        slabs[slabOf(lp[2])].lights.push(lp[0], lp[1], lp[2], l);
      }
      var scale = c.f / c.D / 900;
      var needleW = Math.max(0.8, 1.5 * scale * dpr);
      var lightR = Math.max(6, 24 * scale * dpr);
      ctx.lineCap = 'round';
      for (var si = 0; si < SLABS; si++) {
        var S = slabs[si];
        ctx.globalCompositeOperation = 'source-over';
        ctx.strokeStyle = '#1d140c';
        for (var wi = 0; wi < S.wood.length; wi += 5) {
          ctx.lineWidth = Math.max(1, S.wood[wi + 4] * c.f / c.D * 0.9);
          ctx.beginPath(); ctx.moveTo(S.wood[wi], S.wood[wi + 1]); ctx.lineTo(S.wood[wi + 2], S.wood[wi + 3]); ctx.stroke();
        }
        ctx.lineWidth = needleW;
        for (var bk = 0; bk < 8; bk++) {
          var arr = S.needles[bk];
          if (!arr.length) continue;
          ctx.strokeStyle = SHADES[bk];
          if (bk === 7) ctx.globalAlpha = 0.35 + 0.65 * (si / SLABS);
          ctx.beginPath();
          for (var k2 = 0; k2 < arr.length; k2 += 4) { ctx.moveTo(arr[k2], arr[k2 + 1]); ctx.lineTo(arr[k2 + 2], arr[k2 + 3]); }
          ctx.stroke(); ctx.globalAlpha = 1;
        }
        ctx.globalCompositeOperation = 'lighter';
        for (var li = 0; li < S.lights.length; li += 4) {
          var col2 = cols[S.lights[li + 3]], mx = Math.max(col2[0], col2[1], col2[2]);
          if (mx < 0.02) continue;
          var depthVis = 0.45 + 0.55 * (si / (SLABS - 1));
          var sp = sprite(col2[0] / mx, col2[1] / mx, col2[2] / mx), rr = lightR * (0.85 + 0.3 * depthVis);
          ctx.globalAlpha = Math.min(1, mx) * depthVis;
          ctx.drawImage(sp, S.lights[li] - rr, S.lights[li + 1] - rr, rr * 2, rr * 2);
          var gr2 = rr * 3.2; ctx.globalAlpha = Math.min(1, mx) * depthVis * 0.09;
          ctx.drawImage(sp, S.lights[li] - gr2, S.lights[li + 1] - gr2, gr2 * 2, gr2 * 2);
        }
        ctx.globalAlpha = 1;
      }
      ctx.globalCompositeOperation = 'source-over';
      // falling snow
      ctx.fillStyle = '#e6eeff';
      for (var f = 0; f < flakes.length; f++) {
        var fl = flakes[f];
        ctx.globalAlpha = 0.35 + 0.45 * fl.s;
        ctx.beginPath(); ctx.arc(fl.x + Math.sin(state.t * 2 + fl.p) * 6 * dpr, fl.y, fl.r, 0, TAU); ctx.fill();
      }
      ctx.globalAlpha = 1;
    }

    function step(now) {
      raf = 0;
      if (!state.running) return;
      var dt = state.last ? Math.min(0.05, (now - state.last) / 1000) : 0.016;
      state.last = now;
      var speed = state.params.speed == null ? 1 : state.params.speed;
      state.t += dt * 0.25 * speed;
      if (state.tYaw != null) {
        var d = state.tYaw - state.yaw; state.yaw += d * Math.min(1, dt * 6);
        if (Math.abs(d) < 0.002) { state.yaw = state.tYaw; state.tYaw = null; }
      } else if (state.auto && !dragging) state.yaw += dt * 0.12;
      for (var f = 0; f < flakes.length; f++) {
        var fl = flakes[f]; fl.y += dt * 22 * dpr * (0.4 + fl.s);
        if (fl.y > H) { fl.y = -4; fl.x = Math.random() * W; }
      }
      var t0 = performance.now(); if (resize()) draw(); stats.draw = performance.now() - t0;
      if (state.visible) raf = requestAnimationFrame(step);
    }

    function start() {
      if (reduced && reduced.matches) { state.running = false; if (resize()) draw(); return; }
      state.running = true; state.last = 0;
      if (!raf && state.visible) raf = requestAnimationFrame(step);
    }
    function redraw() { if (!state.running && resize()) draw(); }

    // pointer: drag orbits, wheel and pinch zoom
    var dragging = false, pointers = {}, lastX = 0, lastY = 0, pinch = 0;
    function onDown(e) {
      pointers[e.pointerId] = [e.clientX, e.clientY];
      canvas.setPointerCapture && canvas.setPointerCapture(e.pointerId);
      dragging = true; state.tYaw = null; lastX = e.clientX; lastY = e.clientY;
      var ids = Object.keys(pointers);
      if (ids.length === 2) { var a = pointers[ids[0]], b = pointers[ids[1]]; pinch = Math.hypot(a[0] - b[0], a[1] - b[1]); }
      if (opts.onInteract) opts.onInteract();
    }
    function onMove(e) {
      if (!pointers[e.pointerId]) return;
      pointers[e.pointerId] = [e.clientX, e.clientY];
      var ids = Object.keys(pointers);
      if (ids.length === 2) {
        var a = pointers[ids[0]], b = pointers[ids[1]], d = Math.hypot(a[0] - b[0], a[1] - b[1]);
        if (pinch) setZoom(state.zoom * d / pinch); pinch = d; return;
      }
      var dx = e.clientX - lastX, dy = e.clientY - lastY; lastX = e.clientX; lastY = e.clientY;
      state.yaw += dx * 0.008; state.pitch = Math.max(-0.15, Math.min(0.6, state.pitch + dy * 0.004));
      redraw();
    }
    function onUp(e) { delete pointers[e.pointerId]; pinch = 0; if (!Object.keys(pointers).length) dragging = false; }
    function onWheel(e) { e.preventDefault(); setZoom(state.zoom * Math.exp(-e.deltaY * 0.0012)); }
    function setZoom(z) { state.zoom = Math.max(0.6, Math.min(2.2, z)); redraw(); }
    canvas.addEventListener('pointerdown', onDown);
    canvas.addEventListener('pointermove', onMove);
    canvas.addEventListener('pointerup', onUp);
    canvas.addEventListener('pointercancel', onUp);
    canvas.addEventListener('wheel', onWheel, { passive: false });
    canvas.style.touchAction = 'none';

    var io = window.IntersectionObserver ? new IntersectionObserver(function (es) {
      state.visible = es[0].isIntersecting;
      if (state.visible && state.running && !raf) { state.last = 0; raf = requestAnimationFrame(step); }
    }) : null;
    if (io) io.observe(canvas);
    var ro = window.ResizeObserver ? new ResizeObserver(function () { redraw(); }) : null;
    if (ro) ro.observe(canvas);
    var onReduced = function () { if (reduced.matches) { state.running = false; redraw(); } else start(); };
    if (reduced && reduced.addEventListener) reduced.addEventListener('change', onReduced);

    var VIEWS = { front: 0, right: -Math.PI / 2, back: Math.PI, left: Math.PI / 2 };
    start();
    return {
      stats: stats,
      renderOnce: function () { var t0 = performance.now(); if (resize()) draw(); return performance.now() - t0; },
      setAnimation: function (id) { state.anim = id; redraw(); },
      setParams: function (p) { state.params = p || {}; redraw(); },
      setView: function (v) {
        var target = VIEWS[v]; if (target == null) return;
        var cur = state.yaw % TAU; state.yaw = cur;
        var d = ((target - cur) % TAU + TAU * 1.5) % TAU - Math.PI;
        state.pitch = 0.08; state.auto = false; state.tYaw = cur + d;
        if (!state.running) { state.yaw = state.tYaw; state.tYaw = null; redraw(); }
      },
      setAutoRotate: function (on) { state.auto = !!on; },
      zoomBy: function (k) { setZoom(state.zoom * k); },
      reset: function () { state.zoom = 1; state.pitch = 0.12; state.tYaw = 0.35; redraw(); },
      setFocus: function (f) { state.focus = f; sky = null; W = 0; redraw(); },
      destroy: function () {
        state.running = false; if (raf) cancelAnimationFrame(raf);
        if (io) io.disconnect(); if (ro) ro.disconnect();
        if (reduced && reduced.removeEventListener) reduced.removeEventListener('change', onReduced);
        canvas.removeEventListener('pointerdown', onDown); canvas.removeEventListener('pointermove', onMove);
        canvas.removeEventListener('pointerup', onUp); canvas.removeEventListener('pointercancel', onUp);
        canvas.removeEventListener('wheel', onWheel);
      }
    };
  }

  window.RustmasScene = { mount: mount };
})();
