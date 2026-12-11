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

  function looksLikeDir(s) {
    if (typeof s !== "string" || !s) return false;
    return s === "." || s === ".." || s.includes("/") || s.startsWith("repos");
  }

  function read(pathOrSpec, opts) {
    if (typeof pathOrSpec === "object" && pathOrSpec !== null) {
      const p = pathOrSpec.path ?? pathOrSpec.file;
      return tools.readFile({
        path: p,
        startLine: pathOrSpec.startLine ?? pathOrSpec.start,
        endLine: pathOrSpec.endLine ?? pathOrSpec.end,
      });
    }
    const o = opts || {};
    return tools.readFile({
      path: pathOrSpec,
      startLine: o.startLine ?? o.start,
      endLine: o.endLine ?? o.end,
    });
  }

  function readJson(path) {
    return JSON.parse(read(path));
  }

  function glob(patternOrDir, opts) {
    const o = opts || {};
    const raw = String(patternOrDir || "**/*");
    const hasMeta = /[*?\[{]/.test(raw);
    const files = hasMeta
      ? tools.glob({ pattern: raw, cwd: o.cwd ?? o.dir, ignore: o.ignore })
      : tools.glob({ pattern: "**/*", cwd: raw, ignore: o.ignore });
    let out = Array.isArray(files) ? files : [];
    if (o.maxDepth !== undefined) {
      const maxD = Math.max(0, Number(o.maxDepth) || 0);
      const prefix = !hasMeta && raw !== "." ? raw.replace(/\/+$/, "") + "/" : "";
      out = out.filter((f) => {
        const rel = prefix && f.startsWith(prefix) ? f.slice(prefix.length) : f;
        return rel.split("/").length - 1 <= maxD;
      });
    }
    if (o.limit !== undefined) {
      out = out.slice(0, Math.max(1, Number(o.limit) || 50));
    }
    return out;
  }

  function tree(dir, opts) {
    const o = opts || {};
    const maxDepth = Math.max(1, Number(o.maxDepth ?? 3) || 3);
    const limit = Math.max(1, Number(o.limit ?? 120) || 120);
    const files = glob(dir || ".", { maxDepth, ignore: o.ignore });
    return {
      dir: dir || ".",
      total: files.length,
      truncated: files.length > limit,
      files: files.slice(0, limit),
    };
  }

  function slices(specs, startArg, endArg) {
    if (typeof specs === "string") {
      specs = [{ path: specs, start: startArg, end: endArg }];
    }
    if (!Array.isArray(specs)) {
      throw new TypeError("lib.slices expects an array of { path, start?, end? } specs or (path, start?, end?)");
    }
    return specs.map((spec) => {
      const s = typeof spec === "string" ? { path: spec } : spec;
      const p = s.path ?? s.file;
      const start = Math.max(1, Number(s.start ?? s.startLine ?? 1) || 1);
      const end = Number(s.end ?? s.endLine ?? start + 79) || start + 79;
      const raw = tools.readFile({ path: p, startLine: start, endLine: end });
      return {
        path: p,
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

  function normalizeGrepArgs(a, b, c) {
    // Supports (query, opts?) OR (dir, query, opts?)
    let query = a;
    let opts = b;
    if (typeof b === "string" || b instanceof RegExp) {
      opts = Object.assign({ path: a }, typeof c === "object" && c !== null ? c : {});
      if (typeof c === "number") opts.radius = c;
      query = b;
    }
    const o = opts && typeof opts === "object" ? opts : {};
    const isRegex = query instanceof RegExp || Boolean(o.isRegex);
    const qStr = query instanceof RegExp ? query.source : String(query);
    const caseSensitive =
      query instanceof RegExp
        ? !query.flags.includes("i")
        : o.caseSensitive !== undefined
          ? Boolean(o.caseSensitive)
          : true;
    return {
      query: qStr,
      path: o.path ?? o.dir ?? o.cwd,
      isRegex,
      caseSensitive,
      opts: o,
    };
  }

  function grepSummary(a, b, c) {
    const { query, path, isRegex, caseSensitive, opts: o } = normalizeGrepArgs(a, b, c);
    const maxFiles = Math.max(1, Number(o.maxFiles ?? 15) || 15);
    const maxPerFile = Math.max(1, Number(o.maxPerFile ?? 3) || 3);
    const maxResults = Math.max(1, Number(o.maxResults ?? o.maxMatches ?? 200) || 200);
    const hits = tools.grep({
      query,
      path,
      isRegex,
      caseSensitive,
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

  function grepContext(a, b, c) {
    const { query, path, isRegex, caseSensitive, opts: o } = normalizeGrepArgs(a, b, c);
    const radius = Math.max(0, Number(o.radius ?? 3) || 3);
    const maxHits = Math.max(1, Number(o.maxHits ?? o.maxMatches ?? 10) || 10);
    const hits = tools.grep({
      query,
      path,
      isRegex,
      caseSensitive,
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

  function parseMarkdownHeadings(text) {
    const lines = String(text || "").split("\n");
    const headings = [];
    let inFence = false;
    for (let i = 0; i < lines.length; i++) {
      const ln = lines[i];
      if (/^\s*```/.test(ln)) {
        inFence = !inFence;
        continue;
      }
      if (inFence) continue;
      const m = ln.match(/^(#{1,4})\s+(.+?)\s*$/);
      if (m) {
        headings.push({
          level: m[1].length,
          line: i + 1,
          endLine: lines.length,
          title: m[2].replace(/\s+#+\s*$/, ""),
        });
      }
    }
    for (let i = 0; i < headings.length; i++) {
      for (let j = i + 1; j < headings.length; j++) {
        if (headings[j].level <= headings[i].level) {
          headings[i].endLine = headings[j].line - 1;
          break;
        }
      }
    }
    return { lines, headings };
  }

  function toc(path) {
    const { headings } = parseMarkdownHeadings(read(path));
    return headings;
  }

  function sections(path, query, opts) {
    const o = opts || {};
    const maxSections = Math.max(1, Number(o.maxSections ?? 3) || 3);
    const maxLines = Math.max(10, Number(o.maxLines ?? 120) || 120);
    const { lines, headings } = parseMarkdownHeadings(read(path));
    const rx = query instanceof RegExp ? query : new RegExp(String(query || ""), "i");
    const matched = headings.filter((h) => rx.test(h.title));
    return {
      path,
      matched: matched.length,
      sections: matched.slice(0, maxSections).map((h) => {
        const end = Math.min(h.endLine, h.line + maxLines - 1);
        const body = lines.slice(h.line - 1, end).join("\n");
        return {
          title: h.title,
          level: h.level,
          start: h.line,
          end,
          truncated: end < h.endLine,
          text: numberLines(body, h.line),
        };
      }),
    };
  }

  function scanFiles(pattern, fn, opts) {
    const o = opts || {};
    const limit = Math.max(1, Number(o.limit ?? 20) || 20);
    const files = glob(pattern, { cwd: o.cwd, ignore: o.ignore });
    if (typeof fn !== "function") {
      return {
        scanned: files.length,
        matched: files.length,
        truncated: files.length > limit,
        results: files.slice(0, limit),
      };
    }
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

  function normalizeRwQuery(a, b, c, defaultLim) {
    let query = a;
    let target = ".";
    let lim = defaultLim;
    if (typeof b === "object" && b !== null) {
      target = b.path ?? b.dir ?? ".";
      lim = Math.max(1, Number(b.limit ?? b.max ?? defaultLim) || defaultLim);
    } else if (typeof b === "string") {
      if (looksLikeDir(a) && !looksLikeDir(b)) {
        target = a;
        query = b;
        if (typeof c === "object" && c !== null) {
          lim = Math.max(1, Number(c.limit ?? c.max ?? defaultLim) || defaultLim);
        } else if (c !== undefined) {
          lim = Math.max(1, Number(c) || defaultLim);
        }
      } else {
        target = b || ".";
        if (c !== undefined) lim = Math.max(1, Number(c) || defaultLim);
      }
    } else if (typeof b === "number") {
      lim = Math.max(1, b);
    }
    return { query: String(query), target, lim };
  }

  const rw = {
    orient(path, maxTokensOrOpts, limit) {
      const target = path || ".";
      const isObj = typeof maxTokensOrOpts === "object" && maxTokensOrOpts !== null;
      const mt = Math.max(200, Number(isObj ? maxTokensOrOpts.maxTokens : maxTokensOrOpts ?? 2000) || 2000);
      const lim = Math.max(1, Number(isObj ? maxTokensOrOpts.limit : limit ?? 20) || 20);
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

    locate(a, b, c) {
      const { query: task, target, lim } = normalizeRwQuery(a, b, c, 15);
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

    open(a, b, c) {
      const { query: task, target } = normalizeRwQuery(a, b, c, 3);
      const opts = typeof c === "object" && c !== null ? c : (typeof b === "object" && b !== null ? b : {});
      const topN = Math.max(1, Number(opts.top ?? opts.limit ?? 3) || 3);
      const maxLines = Math.max(10, Number(opts.maxLines ?? 80) || 80);
      const loc = rw.locate(task, target, topN);
      if (typeof loc === "string" || !Array.isArray(loc.items)) return loc;
      const prefix = target && target !== "." ? target.replace(/\/+$/, "") + "/" : "";
      const opened = loc.items.slice(0, topN).map((it) => {
        const filePath = it.file && !it.file.startsWith(prefix) && prefix ? prefix + it.file : it.file;
        const start = Math.max(1, Number(it.line) || 1);
        const end = Math.min(Number(it.endLine) || start + maxLines - 1, start + maxLines - 1);
        const raw = tools.readFile({ path: filePath, startLine: start, endLine: end });
        return {
          sym: it.sym,
          file: filePath,
          line: start,
          endLine: end,
          sig: it.sig,
          text: numberLines(raw, start),
        };
      });
      return { task, path: target, totalLocated: loc.total, opened };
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

    grep(a, b, c) {
      const { query, target, lim } = normalizeRwQuery(a, b, c, 15);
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

    multiCheck(dirs) {
      if (!Array.isArray(dirs)) throw new TypeError("lib.rw.multiCheck expects an array of directories");
      const repos = dirs.map((dir) => {
        const res = rw.check(dir);
        return {
          dir,
          ok: res.ok,
          gating: res.gating,
          regressionsCount: res.regressions.length,
          ...(res.regressions.length > 0 ? { regressions: res.regressions } : {}),
        };
      });
      return {
        ok: repos.every((r) => r.ok),
        totalGating: repos.reduce((sum, r) => sum + r.gating, 0),
        repos,
      };
    },
  };

  const git = {
    status(path) {
      return tools.git.status({ path: path || "." });
    },
    diffStat(path, opts) {
      const o = typeof path === "object" && path !== null ? path : Object.assign({ path: path || "." }, opts || {});
      return tools.git.diffStat(o);
    },
    log(path, limitOrOpts) {
      const base = typeof path === "object" && path !== null ? path : { path: path || "." };
      const extra = typeof limitOrOpts === "number" ? { limit: limitOrOpts } : (limitOrOpts || {});
      return tools.git.log(Object.assign({}, base, extra));
    },
    changedFiles(path, opts) {
      const o = typeof path === "object" && path !== null ? path : Object.assign({ path: path || "." }, opts || {});
      return tools.git.changedFiles(o);
    },
    multiStatus(dirs, opts) {
      if (!Array.isArray(dirs)) throw new TypeError("lib.git.multiStatus expects an array of directories");
      const logN = Math.max(0, Number(opts?.log ?? 1) || 0);
      return dirs.map((dir) => {
        const st = tools.git.status({ path: dir });
        const out = {
          dir,
          branch: st.branch,
          clean: st.clean,
          staged: st.staged,
          unstaged: st.unstaged,
          untracked: st.untracked,
        };
        if (logN > 0) {
          const lg = tools.git.log({ path: dir, limit: logN });
          out.recent = lg.commits;
        }
        return out;
      });
    },
  };

  const lib = Object.freeze({
    read,
    readFile: read,
    readJson,
    glob,
    listFiles: glob,
    tree,
    toc,
    sections,
    slices,
    aroundLine,
    grepSummary,
    grepContext,
    scanFiles,
    batchReplace,
    rw: Object.freeze(rw),
    git: Object.freeze(git),
  });

  globalThis.__cm_lib = lib;
  globalThis.lib = lib;
})();
