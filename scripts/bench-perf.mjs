#!/usr/bin/env node
// Reproducible performance benchmark for BIMbo Core + Factory (HTTP + Chromium WebGL).
// Usage:
//   NODE_PATH="$HOME/.npm/_npx/2e816f9b78bfb8fe/node_modules" node scripts/bench-perf.mjs [origin]
//
// Reads live models only (does not mutate data or commit drafts).

import http from 'node:http';
import https from 'node:https';
import zlib from 'node:zlib';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const origin = process.argv[2] || 'http://127.0.0.1:4100';

function fetchRaw(urlPath, headers = {}) {
  const fullUrl = new URL(urlPath, origin);
  const lib = fullUrl.protocol === 'https:' ? https : http;
  const started = performance.now();
  return new Promise((resolve, reject) => {
    const req = lib.get(
      fullUrl,
      { headers: { 'Accept-Encoding': 'gzip', ...headers } },
      (res) => {
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('end', () => {
          const ms = Math.round((performance.now() - started) * 10) / 10;
          const wire = Buffer.concat(chunks);
          const enc = res.headers['content-encoding'] || null;
          let body = wire;
          if (enc === 'gzip' && wire.length > 0) {
            body = zlib.gunzipSync(wire);
          }
          resolve({
            status: res.statusCode,
            ms,
            wireBytes: wire.length,
            rawBytes: body.length,
            encoding: enc,
            etag: res.headers['etag'] || null,
            cacheControl: res.headers['cache-control'] || null,
            body,
          });
        });
      },
    );
    req.on('error', reject);
  });
}

async function benchHttp(label, path) {
  const cold = await fetchRaw(path);
  const warm = await fetchRaw(path);
  let etag304 = null;
  if (warm.etag) {
    const cond = await fetchRaw(path, { 'If-None-Match': warm.etag });
    etag304 = cond.status === 304;
  }
  return {
    label,
    status: cold.status,
    encoding: cold.encoding,
    wireBytes: cold.wireBytes,
    rawBytes: cold.rawBytes,
    coldMs: cold.ms,
    warmMs: warm.ms,
    etag304,
    cacheControl: cold.cacheControl,
    body: cold.body,
  };
}

function summarizeBmbp(buf) {
  if (buf.length < 12 || buf.subarray(0, 4).toString('ascii') !== 'BMBP') return null;
  const version = buf.readUInt32LE(4);
  const headerLen = buf.readUInt32LE(8);
  const header = JSON.parse(buf.subarray(12, 12 + headerLen).toString('utf8'));
  const meshes = header.meshes || [];
  let triangles = 0;
  for (const m of meshes) triangles += Math.floor((m.idxCount || 0) / 3);
  const templates = header.templates || [];
  const instancedCount = header.instancedCount || (header.instancedMeshes ? header.instancedMeshes.length : 0);
  return {
    version,
    headerBytes: headerLen,
    meshes: meshes.length,
    templates: templates.length,
    instancedCount,
    triangles,
  };
}

async function benchBrowser(playwright, slug, mrNum, studioDoc) {
  const browser = await playwright.chromium.launch({
    args: ['--enable-unsafe-swiftshader', '--enable-precise-memory-info'],
  });
  try {
    const out = {};

    // 1. Factory MR 3D view
    {
      const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
      page.setDefaultTimeout(45000);
      const errors = [];
      page.on('pageerror', (e) => errors.push(e.message.slice(0, 160)));
      await page.addInitScript(() => {
        let calls = 0;
        let multi = 0;
        let uploaded = 0;
        const frames = [];
        const gl = WebGL2RenderingContext.prototype;
        function wrap(obj, key) {
          const fn = obj[key];
          if (!fn || fn.__benchWrapped) return;
          obj[key] = function (...args) {
            if (key === 'bufferData') uploaded += args[1]?.byteLength || Number(args[1]) || 0;
            else if (key.startsWith('multi')) multi += 1;
            else calls += 1;
            return fn.apply(this, args);
          };
          obj[key].__benchWrapped = true;
        }
        for (const k of ['drawArrays', 'drawElements', 'drawArraysInstanced', 'drawElementsInstanced', 'bufferData']) {
          wrap(gl, k);
        }
        const origExt = gl.getExtension;
        gl.getExtension = function (name) {
          const v = origExt.call(this, name);
          if (v && name === 'WEBGL_multi_draw') {
            for (const m of ['multiDrawElementsWEBGL', 'multiDrawArraysWEBGL', 'multiDrawElementsInstancedWEBGL', 'multiDrawArraysInstancedWEBGL']) {
              wrap(v, m);
            }
          }
          return v;
        };
        const origRaf = window.requestAnimationFrame.bind(window);
        window.requestAnimationFrame = (cb) =>
          origRaf((t) => {
            const s = performance.now();
            const c0 = calls;
            const m0 = multi;
            cb(t);
            if (calls !== c0 || multi !== m0) {
              frames.push({ t: Math.round(s), ms: Math.round(performance.now() - s), calls: calls - c0, multi: multi - m0 });
            }
          });
        window.__bench = () => ({
          frameCount: frames.length,
          firstFrame: frames[0] || null,
          lastFrame: frames[frames.length - 1] || null,
          uploadedBytes: uploaded,
          heapBytes: performance.memory?.usedJSHeapSize || null,
        });
      });

      const navStart = performance.now();
      await page.goto(`${origin}/#/repos/${slug}/mr/${mrNum}`);
      await page.waitForFunction(() => {
        const b = window.__bench?.();
        return b && b.frameCount > 0 && (b.lastFrame.calls > 1 || b.lastFrame.multi > 0);
      });
      // Wait for diff scene to finish loading
      await page.waitForFunction(() => {
        const b = window.__bench?.();
        return b && b.uploadedBytes > 50000;
      });
      await page.waitForTimeout(900);
      const beforeContext = await page.evaluate(() => window.__bench());
      const apiRequests = await page.evaluate(() =>
        performance
          .getEntriesByType('resource')
          .filter((r) => r.name.includes('/api/'))
          .map((r) => ({
            path: new URL(r.name).pathname.split('/').slice(-2).join('/') + (new URL(r.name).search ? '?' + new URL(r.name).search.slice(1, 40) : ''),
            transfer: r.transferSize,
            encoded: r.encodedBodySize,
            decoded: r.decodedBodySize,
            ms: Math.round(r.duration),
          })),
      );

      // Idle check
      const f0 = beforeContext.frameCount;
      await page.waitForTimeout(800);
      const idleFrames = (await page.evaluate(() => window.__bench().frameCount)) - f0;

      // Enable context checkbox
      let withContext = null;
      const chk = page.locator('#chk-context');
      if ((await chk.count()) > 0 && !(await chk.isChecked())) {
        await chk.check();
        await page.waitForTimeout(1100);
        withContext = await page.evaluate(() => window.__bench());
      }

      out.mr = {
        wallToLoadedMs: Math.round(performance.now() - navStart),
        firstFrame: beforeContext.firstFrame,
        diffFrame: beforeContext.lastFrame,
        contextFrame: withContext?.lastFrame || null,
        uploadedBytes: beforeContext.uploadedBytes,
        contextUploadedBytes: withContext?.uploadedBytes || null,
        heapBytes: beforeContext.heapBytes,
        idleFrames,
        apiCount: apiRequests.length,
        apiEncodedBytes: apiRequests.reduce((s, r) => s + (r.encoded || 0), 0),
        apiDecodedBytes: apiRequests.reduce((s, r) => s + (r.decoded || 0), 0),
        apiRequests,
        errors,
      };
      await page.close();
    }

    // 2. BIMbo 3D Studio
    if (studioDoc) {
      const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
      page.setDefaultTimeout(45000);
      const errors = [];
      const wsInbound = [];
      page.on('pageerror', (e) => errors.push(e.message.slice(0, 160)));
      page.on('websocket', (ws) =>
        ws.on('framereceived', (d) => wsInbound.push(Buffer.byteLength(d.payload))),
      );
      await page.addInitScript(() => {
        let calls = 0;
        let multi = 0;
        let uploaded = 0;
        const frames = [];
        const gl = WebGL2RenderingContext.prototype;
        function wrap(obj, key) {
          const fn = obj[key];
          if (!fn || fn.__benchWrapped) return;
          obj[key] = function (...args) {
            if (key === 'bufferData') uploaded += args[1]?.byteLength || Number(args[1]) || 0;
            else if (key.startsWith('multi')) multi += 1;
            else calls += 1;
            return fn.apply(this, args);
          };
          obj[key].__benchWrapped = true;
        }
        for (const k of ['drawArrays', 'drawElements', 'drawArraysInstanced', 'drawElementsInstanced', 'bufferData']) {
          wrap(gl, k);
        }
        const origExt = gl.getExtension;
        gl.getExtension = function (name) {
          const v = origExt.call(this, name);
          if (v && name === 'WEBGL_multi_draw') {
            for (const m of ['multiDrawElementsWEBGL', 'multiDrawArraysWEBGL', 'multiDrawElementsInstancedWEBGL', 'multiDrawArraysInstancedWEBGL']) {
              wrap(v, m);
            }
          }
          return v;
        };
        const origRaf = window.requestAnimationFrame.bind(window);
        window.requestAnimationFrame = (cb) =>
          origRaf((t) => {
            const s = performance.now();
            const c0 = calls;
            const m0 = multi;
            cb(t);
            if (calls !== c0 || multi !== m0) {
              frames.push({ t: Math.round(s), ms: Math.round(performance.now() - s), calls: calls - c0, multi: multi - m0 });
            }
          });
        window.__bench = () => ({
          frameCount: frames.length,
          firstModelFrame: frames.find((f) => f.multi > 0 || f.calls > 20) || frames[0] || null,
          lastFrame: frames[frames.length - 1] || null,
          uploadedBytes: uploaded,
          heapBytes: performance.memory?.usedJSHeapSize || null,
        });
      });

      await page.goto(`${origin}/studio/?doc=${encodeURIComponent(studioDoc)}&repo=${slug}&branch=vk-1&mr=${mrNum}`);
      await page.waitForFunction(() => {
        const b = window.__bench?.();
        return b && b.uploadedBytes > 50000 && b.firstModelFrame;
      });
      await page.waitForTimeout(1400);
      const snap = await page.evaluate(() => window.__bench());
      const f0 = snap.frameCount;
      await page.waitForTimeout(1000);
      const idleFrames = (await page.evaluate(() => window.__bench().frameCount)) - f0;

      const apiRequests = await page.evaluate(() =>
        performance
          .getEntriesByType('resource')
          .filter((r) => r.name.includes('/api/'))
          .map((r) => ({
            endpoint: new URL(r.name).pathname.split('/').pop(),
            encoded: r.encodedBodySize,
            decoded: r.decodedBodySize,
            ms: Math.round(r.duration),
          })),
      );
      const endpointCounts = {};
      for (const r of apiRequests) {
        endpointCounts[r.endpoint] = (endpointCounts[r.endpoint] || 0) + 1;
      }

      out.studio = {
        firstModelFrame: snap.firstModelFrame,
        lastFrame: snap.lastFrame,
        uploadedBytes: snap.uploadedBytes,
        heapBytes: snap.heapBytes,
        idleFramesPerSec: idleFrames,
        wsInboundBytes: wsInbound,
        apiCount: apiRequests.length,
        endpointCounts,
        apiEncodedBytes: apiRequests.reduce((s, r) => s + (r.encoded || 0), 0),
        apiDecodedBytes: apiRequests.reduce((s, r) => s + (r.decoded || 0), 0),
        errors,
      };
      await page.close();
    }

    return out;
  } finally {
    await browser.close();
  }
}

async function main() {
  const report = { origin, timestamp: new Date().toISOString(), http: {}, browser: {} };

  // Check available repos
  const reposRes = await fetchRaw('/factory/api/v1/repos');
  const repos = JSON.parse(reposRes.body.toString('utf8'));
  const slugs = new Set(repos.map((r) => r.slug));

  if (slugs.has('jk-rechnoy')) {
    const jkMr = await benchHttp('jk-rechnoy MR !1', '/factory/api/v1/repos/jk-rechnoy/mrs/1?compact=true&preview=true');
    const jkBase = await benchHttp('jk-rechnoy MR !1 base BMBP', '/factory/api/v1/repos/jk-rechnoy/mrs/1/render-plan?side=base&binary=true');
    const jkHead = await benchHttp('jk-rechnoy MR !1 head BMBP', '/factory/api/v1/repos/jk-rechnoy/mrs/1/render-plan?side=head&binary=true');
    report.http.jkRechnoy = {
      mr: { ...jkMr, body: undefined },
      baseBmbp: { ...jkBase, body: undefined, bmbp: summarizeBmbp(jkBase.body) },
      headBmbp: { ...jkHead, body: undefined, bmbp: summarizeBmbp(jkHead.body) },
    };
  }

  if (slugs.has('swiss-dwellings-18565')) {
    const mrRes = await benchHttp(
      'swiss MR !1 (compact+preview)',
      '/factory/api/v1/repos/swiss-dwellings-18565/mrs/1?compact=true&preview=true',
    );
    const mrJson = JSON.parse(mrRes.body.toString('utf8'));
    const draftRev = mrJson.draftRevision;
    const revQs = draftRev != null ? `&expectedDraftRevision=${draftRev}` : '';

    const baseRes = await benchHttp(
      'swiss MR !1 base BMBP',
      `/factory/api/v1/repos/swiss-dwellings-18565/mrs/1/render-plan?side=base&binary=true&spaces=true&grid=true${revQs}`,
    );
    const headRes = await benchHttp(
      'swiss MR !1 head BMBP',
      `/factory/api/v1/repos/swiss-dwellings-18565/mrs/1/render-plan?side=head&binary=true&spaces=true&grid=true${revQs}`,
    );
    const studioMain = await benchHttp(
      'swiss Studio main BMBP',
      '/api/v1/docs/ws%3Aswiss-dwellings-18565%3Amain/render-plan.bin?spaces=true&grid=true&openings=true',
    );
    const studioVk1 = await benchHttp(
      'swiss Studio vk-1 BMBP',
      '/api/v1/docs/ws%3Aswiss-dwellings-18565%3Avk-1/render-plan.bin?spaces=true&grid=true&openings=true',
    );

    report.http.swiss = {
      draftRevision: draftRev,
      mr: { ...mrRes, body: undefined },
      baseBmbp: { ...baseRes, body: undefined, bmbp: summarizeBmbp(baseRes.body) },
      headBmbp: { ...headRes, body: undefined, bmbp: summarizeBmbp(headRes.body) },
      studioMainBmbp: { ...studioMain, body: undefined, bmbp: summarizeBmbp(studioMain.body) },
      studioVk1Bmbp: { ...studioVk1, body: undefined, bmbp: summarizeBmbp(studioVk1.body) },
    };

    try {
      const playwright = require('playwright');
      report.browser.swiss = await benchBrowser(
        playwright,
        'swiss-dwellings-18565',
        1,
        'ws:swiss-dwellings-18565:vk-1',
      );
    } catch (err) {
      report.browser.error = String(err.message || err);
    }
  }

  console.log(JSON.stringify(report, null, 2));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
