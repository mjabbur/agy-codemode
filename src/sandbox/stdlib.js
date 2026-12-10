(function() {
  const tools = globalThis.__cm_tools;

  function stripXmlComments(s) {
    return String(s || "").replace(/<!--[\s\S]*?-->/g, "").trim();
  }

  function decodeXml(s) {
    return String(s || "")
      .replace(/&lt;/g, "<")
      .replace(/&gt;/g, ">")
      .replace(/&quot;/g, '"')
      .replace(/&apos;/g, "'")
      .replace(/&amp;/g, "&");
  }

  function attr(tag, name) {
    const m = tag.match(new RegExp(`\\b${name}="([^"]*)"`));
    return m ? decodeXml(m[1]) : undefined;
  }

  function numberLines(text, startLine) {
    const lines = String(text || "").split("\n");
    return lines.map((line, i) => `${startLine + i}: ${line}`).join("\n");
  }

  function slices(specs) {
    if (!Array.isArray(specs)) {
      throw new TypeError("lib.slices expects an array of { path, start?, end? } specs");
    }
    return specs.map((spec) => {
      const s = typeof spec === "string" ? { path: spec } : spec;
      const start = Math.max(1, Number(s.start ?? s.startLine ?? 1) || 1);
      const end = Number(s.end ?? s.endLine ?? start + 79) || start + 79;
      const raw = tools.readFile({ path: s.path, startLine: start, endLine: end });
      return {
        path: s.path,
        start,
        end,
        text: numberLines(raw, start),
      };
    });
  }

  function aroundLine(path, line, radius) {
    const ln = Math.max(1, Number(line) || 1);
    const rad = Math.max(1, Number(radius ?? 15) || 15);
    const start = Math.max(1, ln - rad);
    const end = ln + rad;
    const raw = tools.readFile({ path, startLine: start, endLine: end });
    return {
      path,
      line: ln,
      start,
      end,
      text: numberLines(raw, start),
    };
  }

  function grepSummary(query, opts) {
    const o = opts || {};
    const maxFiles = Math.max(1, Number(o.maxFiles ?? 15) || 15);
    const maxPerFile = Math.max(1, Number(o.maxPerFile ?? 3) || 3);
    const maxResults = Math.max(1, Number(o.maxResults ?? 200) || 200);
    const hits = tools.grep({
      query,
      path: o.path,
      isRegex: Boolean(o.isRegex),
      caseSensitive: o.caseSensitive !== undefined ? Boolean(o.caseSensitive) : true,
      maxResults,
    });
    const byFile = new Map();
    for (const h of hits) {
      let entry = byFile.get(h.file);
      if (!entry) {
        entry = { file: h.file, count: 0, samples: [] };
        byFile.set(h.file, entry);
      }
      entry.count++;
      if (entry.samples.length < maxPerFile) {
        entry.samples.push({
          line: h.line,
          text: String(h.text || "").trim().slice(0, 140),
        });
      }
    }
    const sorted = Array.from(byFile.values()).sort(
      (a, b) => b.count - a.count || a.file.localeCompare(b.file)
    );
    return {
      query,
      totalHits: hits.length,
      totalFiles: sorted.length,
      files: sorted.slice(0, maxFiles),
    };
  }

  function grepContext(query, opts) {
    const o = opts || {};
    const radius = Math.max(0, Number(o.radius ?? 3) || 3);
    const maxHits = Math.max(1, Number(o.maxHits ?? 10) || 10);
    const hits = tools.grep({
      query,
      path: o.path,
      isRegex: Boolean(o.isRegex),
      caseSensitive: o.caseSensitive !== undefined ? Boolean(o.caseSensitive) : true,
      maxResults: maxHits,
    });
    return hits.map((h) => {
      const start = Math.max(1, h.line - radius);
      const end = h.line + radius;
      const raw = tools.readFile({ path: h.file, startLine: start, endLine: end });
      return {
        file: h.file,
        line: h.line,
        snippet: numberLines(raw, start),
      };
    });
  }

  function scanFiles(pattern, fn, opts) {
    const o = opts || {};
    const limit = Math.max(1, Number(o.limit ?? 20) || 20);
    const files = tools.glob({ pattern, cwd: o.cwd, ignore: o.ignore });
    const results = [];
    let matched = 0;
    for (const file of files) {
      const content = tools.readFile({ path: file });
      const res = fn(content, file);
      if (res !== undefined && res !== null && res !== false) {
        matched++;
        if (results.length < limit) {
          results.push(res === true ? file : res);
        }
      }
    }
    return {
      scanned: files.length,
      matched,
      truncated: matched > results.length,
      results,
    };
  }

  function batchReplace(pattern, from, to, opts) {
    const o = opts || {};
    const maxFiles = Math.max(1, Number(o.maxFiles ?? 50) || 50);
    const files = tools.glob({ pattern, cwd: o.cwd, ignore: o.ignore });
    const isRegex = Boolean(o.isRegex) || from instanceof RegExp;
    const rx = isRegex
      ? (from instanceof RegExp
          ? new RegExp(from.source, from.flags.includes("g") ? from.flags : from.flags + "g")
          : new RegExp(String(from), o.flags || "g"))
      : null;

    const changed = [];
    let totalReplacements = 0;
    for (const file of files) {
      if (changed.length >= maxFiles) break;
      const src = tools.readFile({ path: file });
      let count = 0;
      let next = src;
      if (rx) {
        rx.lastIndex = 0;
        next = src.replace(rx, (...args) => {
          count++;
          if (typeof to === "function") return to(...args);
          return String(to);
        });
      } else {
        const needle = String(from);
        if (!needle) throw new Error("lib.batchReplace: 'from' must be non-empty");
        const parts = src.split(needle);
        count = parts.length - 1;
        if (count > 0) {
          next = parts.join(String(to));
        }
      }
      if (count > 0 && next !== src) {
        tools.writeFile({ path: file, content: next });
        changed.push({ file, count });
        totalReplacements += count;
      }
    }
    return {
      scanned: files.length,
      filesChanged: changed.length,
      replacements: totalReplacements,
      files: changed,
    };
  }

  const rw = {
    orient(path, maxTokens, limit) {
      const target = path || ".";
      const mt = Math.max(200, Number(maxTokens ?? 2000) || 2000);
      const lim = Math.max(1, Number(limit ?? 20) || 20);
      const m = tools.ripwire.map({ path: target, maxTokens: mt, json: true });
      if (typeof m === "string") return stripXmlComments(m);
      const rows = Array.isArray(m.r) ? m.r : [];
      return {
        files: m.files,
        symbols: m.symbols,
        edges: m.edges,
        estTokens: m.est_tokens,
        top: rows.slice(0, lim).map((f) => ({
          file: f.p,
          symbols: (Array.isArray(f.s) ? f.s : [])
            .slice(0, 8)
            .map((s) => (s.sc ? `${s.sc}.${s.n}` : s.n)),
        })),
      };
    },

    locate(task, path, limit) {
      const target = path || ".";
      const lim = Math.max(1, Number(limit ?? 15) || 15);
      const res = tools.ripwire.for({ task, path: target, signaturesOnly: true, json: true });
      if (typeof res === "string") return stripXmlComments(res);
      const sigs = Array.isArray(res.sigs) ? res.sigs : [];
      return {
        task,
        confidence: res.confidence,
        total: sigs.length,
        items: sigs.slice(0, lim).map((s) => ({
          sym: s.n,
          file: s.p,
          line: s.l,
          endLine: s.e,
          callers: s.in ?? 0,
          sig: s.sig,
        })),
      };
    },

    inspect(symbol, path) {
      const target = path || ".";
      const raw = stripXmlComments(tools.ripwire.expand({ symbol, path: target }));
      const bodies = [];
      const bodyRe = /<b\s+([^>]+)><!\[CDATA\[([\s\S]*?)\]\]>(?:<calls[^>]*>([\s\S]*?)<\/calls>)?<\/b>/g;
      let m;
      while ((m = bodyRe.exec(raw)) !== null) {
        const hdr = m[1];
        const body = m[2];
        const callsXml = m[3] || "";
        const callees = [];
        const callRe = /<c\s+([^>]+)>([\s\S]*?)<\/c>/g;
        let cm;
        while ((cm = callRe.exec(callsXml)) !== null) {
          callees.push({
            name: attr(cm[1], "n"),
            line: Number(attr(cm[1], "l")) || undefined,
            sig: decodeXml(cm[2]).trim(),
          });
        }
        bodies.push({
          name: attr(hdr, "n"),
          kind: attr(hdr, "t"),
          file: attr(hdr, "p"),
          line: Number(attr(hdr, "l")) || undefined,
          body,
          callees,
        });
      }
      if (bodies.length === 0) {
        return { symbol, raw };
      }
      return { symbol, bodies };
    },

    blast(symbol, path, limit) {
      const target = path || ".";
      const lim = Math.max(1, Number(limit ?? 20) || 20);
      const callersRes = tools.ripwire.callers({ symbol, path: target });
      const impactRes = tools.ripwire.impact({ symbol, path: target });
      const callers = Array.isArray(callersRes?.callers) ? callersRes.callers : [];
      const impact = Array.isArray(impactRes?.impact) ? impactRes.impact : [];
      const importers = Array.isArray(impactRes?.import_reach) ? impactRes.import_reach : [];
      return {
        symbol,
        directCallersCount: callersRes?.count ?? callers.length,
        directCallers: callers.slice(0, lim).map((c) => ({
          name: c.n,
          at: c.p,
          sites: c.sites_at,
        })),
        reaches: impactRes?.reaches ?? impact.length,
        impacted: impact.slice(0, lim).map((x) => ({
          depth: x.d,
          name: x.n,
          at: x.p,
        })),
        importersCount: impactRes?.importers ?? importers.length,
        importers: importers.slice(0, lim),
      };
    },

    grep(query, path, limit) {
      const target = path || ".";
      const lim = Math.max(1, Number(limit ?? 15) || 15);
      const raw = stripXmlComments(tools.ripwire.grep({ query, path: target }));
      const hits = [];
      const fileRe = /<f\s+([^>]+)>([\s\S]*?)<\/f>/g;
      let fm;
      while ((fm = fileRe.exec(raw)) !== null) {
        const file = attr(fm[1], "p");
        const hitRe = /<hit\s+([^>]+)>(?:<!\[CDATA\[([\s\S]*?)\]\]>|([\s\S]*?))<\/hit>/g;
        let hm;
        while ((hm = hitRe.exec(fm[2])) !== null) {
          const text = (hm[2] !== undefined ? hm[2] : decodeXml(hm[3] || "")).trim().slice(0, 140);
          hits.push({
            file,
            line: Number(attr(hm[1], "l")) || undefined,
            sym: attr(hm[1], "in"),
            text,
          });
        }
      }
      if (hits.length === 0) {
        return { query, totalShown: 0, raw };
      }
      return {
        query,
        totalShown: hits.length,
        hits: hits.slice(0, lim),
      };
    },

    check(path, symbols) {
      const target = path || ".";
      const syms = Array.isArray(symbols) ? symbols : (symbols ? [String(symbols)] : []);
      const qd = tools.ripwire.qualityDelta({ path: target });
      const cleanQd = stripXmlComments(qd?.output || "");
      const regressions = [];
      const rowRe = /<r\s+([^>]+?)\/?>(?:<\/r>)?/g;
      let rm;
      while ((rm = rowRe.exec(cleanQd)) !== null) {
        regressions.push({
          kind: attr(rm[1], "kind"),
          sym: attr(rm[1], "sym"),
          file: attr(rm[1], "p"),
          was: attr(rm[1], "was"),
          now: attr(rm[1], "now"),
          sev: attr(rm[1], "sev") || "major",
          origin: attr(rm[1], "origin") || "preexisting-worse",
        });
      }
      const gatingMatch = cleanQd.match(/\bgating="(\d+)"/);
      const gating = gatingMatch ? Number(gatingMatch[1]) : (qd?.exitCode === 2 ? regressions.length : 0);

      const editChecks = syms.map((sym) => {
        const ecRaw = stripXmlComments(tools.ripwire.editCheck({ symbol: sym, path: target }));
        const status = (ecRaw.match(/\bstatus="([^"]+)"/) || [])[1] || "unknown";
        const incompatible = [];
        const cRe = /<c\s+([^>]+?)\/?>(?:<\/c>)?/g;
        let cm;
        while ((cm = cRe.exec(ecRaw)) !== null) {
          if (attr(cm[1], "incompatible") === "1") {
            incompatible.push({
              name: attr(cm[1], "n"),
              at: attr(cm[1], "p"),
              sites: attr(cm[1], "sites_l"),
            });
          }
        }
        return { symbol: sym, status, incompatible };
      });

      const hasIncompatible = editChecks.some((e) => e.incompatible.length > 0);
      return {
        ok: (qd?.exitCode ?? 0) === 0 && !hasIncompatible,
        exitCode: qd?.exitCode ?? 0,
        gating,
        regressions,
        editChecks,
      };
    },
  };

  const lib = Object.freeze({
    slices,
    aroundLine,
    grepSummary,
    grepContext,
    scanFiles,
    batchReplace,
    rw: Object.freeze(rw),
  });

  globalThis.__cm_lib = lib;
  globalThis.lib = lib;
})();
