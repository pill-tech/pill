// What a JSX `ref` callback may not do under Solid's development build: register a cleanup (`onCleanup`:
// CLEANUP_IN_FORBIDDEN_SCOPE) or make a memo, effect, root or component (PRIMITIVE_IN_EFFECT_CALLBACK; in dev every
// component is drawn in a root of its own, `observedComponent`). Either throws there, and a throw while the screen is
// drawn halts the whole app (REACTIVITY_HALTED); the production build does not check, so only `npm run dev` shows it.
// Read with the TypeScript checker: every call a ref makes, and every call the app's own helpers it calls make,
// followed to its declaration, until one is such a Solid primitive. A ref whose function cannot be found is
// returned as unresolved, never passed over; so is every call inside a ref (or a helper it reaches) the scan cannot
// read: a parameter, a prop or other type's member none of the app's objects or JSX attributes fills readably, a
// package's that uses Solid. A member is read as what the app writes to it, a `let` as every value it is given, and a
// value typed as Solid's accessor or setter as Solid's.
// What it cannot see: a member's values are found by contextual type only (an object literal, JSX attribute or spread
// written to the type, an assignment to a value of it), so a value made without one (an untyped literal later passed
// as the type, a class's instance) is not read where a typed write also exists. A conditional between two functions of
// one type (`c ? calm : noisy`) is read as the checker reduces it, one branch.

import { readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import ts from "typescript";

/** Solid primitives that throw when a ref callback calls them (`@solidjs/signals` dev build). */
const FORBIDDEN = new Set([
  "onCleanup",
  "createMemo",
  "createEffect",
  "createRenderEffect",
  "createTrackedEffect",
  "onSettled",
  "createRoot",
  "createOwner",
  "createProjection",
  "createReaction",
  "mapArray",
  "repeat",
  "children",
  "render",
  "hydrate",
]);
/** Plain state, unless given a function: then a derived (computed) one, which is a primitive too. */
const DERIVED_WITH_FN = new Set(["createSignal", "createStore", "createOptimistic", "createOptimisticStore"]);
/** Solid calls that run the function they are given at once, in the caller's scope: still the ref's. */
const RUNS_AT_ONCE = new Set(["untrack", "runWithOwner", "batch"]);

const isFn = (n) => ts.isArrowFunction(n) || ts.isFunctionExpression(n) || ts.isFunctionDeclaration(n) || ts.isMethodDeclaration(n);
const isJsxTag = (n) => ts.isJsxOpeningElement(n) || ts.isJsxSelfClosingElement(n);
const keyOf = (n) => (n && (ts.isIdentifier(n) || ts.isPrivateIdentifier(n) || ts.isStringLiteralLike(n) || ts.isNumericLiteral(n)) ? n.text : n?.getText());

/** The app's compiler options, from its tsconfig. */
export function appOptions(appDir) {
  const path = ts.findConfigFile(appDir, ts.sys.fileExists, "tsconfig.json");
  const cfg = ts.parseJsonConfigFileContent(ts.readConfigFile(path, ts.sys.readFile).config, ts.sys, dirname(path));
  return { files: cfg.fileNames, options: cfg.options };
}

/**
 * Every ref in `files` (or the app's own sources) that reaches a forbidden primitive, and every ref whose function
 * could not be found. `violations`: `{ at, path }`, `at` the ref as `file:line` relative to `appDir`, `path` the calls
 * that lead there, each `name (file:line)`. `unresolved`: `{ at, ref, path? }`, the ref's expression as written, and
 * when the ref was read but a call in it was not, `path` the calls that lead to that one.
 */
export function refScope(appDir, files) {
  const app = appOptions(appDir);
  const roots = files ?? app.files;
  const program = ts.createProgram(roots, app.options);
  const checker = program.getTypeChecker();
  const fromSolid = (d) => /node_modules[\\/](solid-js|@solidjs)[\\/]/.test(d.getSourceFile().fileName);
  const ours = (d) => !d.getSourceFile().isDeclarationFile && !/node_modules/.test(d.getSourceFile().fileName);
  const symbolOf = (expr) => {
    let s = checker.getSymbolAtLocation(expr);
    if (s && s.flags & ts.SymbolFlags.Alias) s = checker.getAliasedSymbol(s);
    return s;
  };
  const loc = (n) => {
    const sf = n.getSourceFile();
    return `${relative(appDir, sf.fileName)}:${sf.getLineAndCharacterOfPosition(n.getStart()).line + 1}`;
  };
  // The bodies of the app's own functions an expression names: a function, a `const` holding one, an object's
  // property or shorthand holding one, else whatever its type's call signatures were declared as (a closure a
  // factory returns, a destructured one). Empty when it names nothing of ours with a body.
  // What a factory hands back to a name: `const f = make()` takes what `make` returns, `const [, f] = make()` its
  // element at that place, `const { f } = make()` its property of that name.
  const returnedTo = (d, seen) => {
    let decl = d;
    const path = [];
    while (ts.isBindingElement(decl)) {
      const pattern = decl.parent;
      if (ts.isArrayBindingPattern(pattern)) path.unshift(pattern.elements.indexOf(decl));
      else path.unshift(keyOf(decl.propertyName ?? decl.name));
      decl = pattern.parent;
    }
    if (!ts.isVariableDeclaration(decl) || !decl.initializer || !ts.isCallExpression(decl.initializer)) return [];
    return returnedBy(decl.initializer, path, seen);
  };
  // What a body hands back: its expression, or every `return`'s (not those of the functions it only defines).
  const returnsOf = (body) => {
    if (!ts.isBlock(body)) return [body];
    const out = [];
    (function walk(n) { if (n !== body && isFn(n)) return; if (ts.isReturnStatement(n) && n.expression) out.push(n.expression); ts.forEachChild(n, walk); })(body);
    return out;
  };
  const returnedBy = (call, path, seen) => {
    const out = [];
    for (const factory of bodiesOf(call.expression, seen)) {
      for (let r of returnsOf(factory)) {
        for (const step of path) {
          while (ts.isParenthesizedExpression(r) || ts.isAsExpression(r)) r = r.expression;
          if (typeof step === "number" && ts.isArrayLiteralExpression(r)) r = r.elements[step];
          else if (typeof step === "string" && ts.isObjectLiteralExpression(r)) r = r.properties.find((p) => keyOf(p.name) === step)?.initializer ?? r.properties.find((p) => keyOf(p.name) === step)?.name;
          else r = undefined;
          if (!r) break;
        }
        if (r) out.push(...bodiesOf(r, seen));
      }
    }
    return out;
  };
  // Where a value of the app's comes from when its declaration has no body: a type's member (`area` in
  // `type CommentFold`, a component's prop) is whatever the app's objects written to that type put there (an object
  // literal's property, a JSX attribute, a spread into either), each found by its contextual type; a `let` is its
  // initializer and every assignment to it. `bodies`: what those hold; `open`: one of them (or none at all) unread.
  // Assignments that may give a function: `=` and the logical ones (`??=`, `||=`, `&&=`); to a name (`assigns`), to a
  // value's member by name (`x.m = v`, `x["m"] = v`: `members`), or as a destructuring's target (`targets`: unread).
  const GIVES = new Set([ts.SyntaxKind.EqualsToken, ts.SyntaxKind.QuestionQuestionEqualsToken, ts.SyntaxKind.BarBarEqualsToken, ts.SyntaxKind.AmpersandAmpersandEqualsToken]);
  let index;
  const indexed = () => {
    if (index) return index;
    index = { props: new Map(), spreads: [], assigns: new Map(), members: new Map(), targets: new Map() };
    const add = (m, k, v) => (m.has(k) ? m.get(k).push(v) : m.set(k, [v]));
    const target = (t) => {
      if (ts.isIdentifier(t)) add(index.targets, t.text, t);
      else if (ts.isArrayLiteralExpression(t)) t.elements.forEach(target);
      else if (ts.isObjectLiteralExpression(t))
        for (const p of t.properties) target(ts.isShorthandPropertyAssignment(p) ? p.name : ts.isPropertyAssignment(p) ? p.initializer : ts.isSpreadAssignment(p) ? p.expression : p);
      else if (ts.isSpreadElement(t) || ts.isParenthesizedExpression(t)) target(t.expression);
      else if (ts.isBinaryExpression(t) && t.operatorToken.kind === ts.SyntaxKind.EqualsToken) target(t.left);
    };
    for (const sf of program.getSourceFiles()) {
      if (sf.isDeclarationFile || /node_modules/.test(sf.fileName)) continue;
      (function walk(n) {
        if (ts.isObjectLiteralExpression(n)) {
          for (const p of n.properties) if (ts.isSpreadAssignment(p)) index.spreads.push(p);
          else if (p.name) add(index.props, keyOf(p.name), p);
        } else if (ts.isJsxAttribute(n)) add(index.props, keyOf(n.name), n);
        else if (ts.isJsxSpreadAttribute(n)) index.spreads.push(n);
        else if (ts.isBinaryExpression(n) && GIVES.has(n.operatorToken.kind)) {
          const l = n.left;
          if (ts.isIdentifier(l)) add(index.assigns, l.text, n);
          else if (ts.isPropertyAccessExpression(l)) add(index.members, l.name.text, n);
          else if (ts.isElementAccessExpression(l) && ts.isStringLiteralLike(l.argumentExpression)) add(index.members, l.argumentExpression.text, n);
          else if (n.operatorToken.kind === ts.SyntaxKind.EqualsToken) target(l);
        } else if ((ts.isForOfStatement(n) || ts.isForInStatement(n)) && !ts.isVariableDeclarationList(n.initializer)) target(n.initializer);
        ts.forEachChild(n, walk);
      })(sf);
    }
    return index;
  };
  const isMember = (d) => ts.isPropertySignature(d) || ts.isMethodSignature(d);
  const isLet = (d) => ts.isVariableDeclaration(d) && ts.isIdentifier(d.name) && !(ts.getCombinedNodeFlags(d) & ts.NodeFlags.Const);
  // Whether the app draws a component with the props type a member is in: JSX attributes by any other of its members'
  // names, or a spread into it. Only JSX: any other write is read as a fill, so none found leaves the member unread.
  const written = (d) => {
    const { props, spreads } = indexed();
    const ofType = (n) => {
      const t = checker.getContextualType(n);
      return !!t && (t.isUnion() ? t.types : [t]).some((x) => x.getProperties().some((p) => p.declarations?.some((m) => m.parent === d.parent)));
    };
    const siblings = (d.parent.members ?? []).filter((m) => m !== d && m.name).map((m) => keyOf(m.name));
    return siblings.some((k) => (props.get(k) ?? []).some((p) => ts.isJsxAttribute(p) && ofType(p.parent))) || spreads.some((sp) => ts.isJsxSpreadAttribute(sp) && ofType(sp.parent));
  };
  // Memoized, but never a result cut short by a cycle (a member filled from another filled from it): as `reach` does,
  // that is right for this walk only, and kept it would hide what the cycle's other end gives.
  const filled = new Map();
  const filling = new Set();
  let fillCuts = 0;
  const fills = (d) => {
    if (filled.has(d)) return filled.get(d);
    if (filling.has(d)) {
      fillCuts++;
      return { bodies: [], open: false };
    }
    filling.add(d);
    const cutsBefore = fillCuts;
    try {
      const out = fillsOf(d);
      if (fillCuts === cutsBefore) filled.set(d, out);
      return out;
    } finally {
      filling.delete(d);
    }
  };
  const fillsOf = (d) => {
    const out = { bodies: [], open: false };
    const { props, spreads, assigns, members, targets } = indexed();
    const reads = [];
    if (isMember(d)) {
      const name = keyOf(d.name);
      const typed = (n) => {
        const t = checker.getContextualType(n);
        return !!t && (t.isUnion() ? t.types : [t]).some((x) => x.getProperty(name)?.declarations?.includes(d));
      };
      for (const p of props.get(name) ?? []) {
        if (!typed(p.parent)) continue;
        if (ts.isMethodDeclaration(p)) reads.push({ bodies: p.body ? [p.body] : [], open: !p.body });
        else if (ts.isShorthandPropertyAssignment(p)) {
          const v = checker.getShorthandAssignmentValueSymbol(p);
          reads.push({ bodies: (v?.declarations ?? []).flatMap((x) => bodiesOfDecl(x, new Set())), open: unreadable(v, p.name) });
        } else if (ts.isGetAccessorDeclaration(p)) {
          // A getter: what it returns.
          const given = p.body ? returnsOf(p.body) : [];
          if (!given.length) reads.push({ bodies: [], open: true });
          for (const x of given) reads.push(readOf(x));
        } else if (ts.isJsxAttribute(p)) {
          const x = p.initializer && ts.isJsxExpression(p.initializer) ? p.initializer.expression : undefined;
          if (x) reads.push(readOf(x));
        } else if (ts.isPropertyAssignment(p)) reads.push(readOf(p.initializer));
        else reads.push({ bodies: [], open: true });
      }
      // Written later to a value of the type: `x.m = v`, `x["m"] ??= v`.
      for (const a of members.get(name) ?? []) {
        const t = checker.getTypeAtLocation(a.left.expression).getNonNullableType();
        if ((t.isUnion() ? t.types : [t]).some((x) => x.getProperty(name)?.declarations?.includes(d))) reads.push(readOf(a.right));
      }
      for (const sp of spreads) {
        if (!typed(sp.parent)) continue;
        const v = checker.getTypeAtLocation(sp.expression).getNonNullableType().getProperty(name);
        if (v) reads.push({ bodies: (v.declarations ?? []).flatMap((x) => bodiesOfDecl(x, new Set())), open: unreadable(v) });
      }
    } else {
      if (d.initializer) reads.push(readOf(d.initializer));
      const s = symbolOf(d.name);
      for (const a of assigns.get(d.name.text) ?? []) if (symbolOf(a.left) === s) reads.push(readOf(a.right));
      // A destructuring's target (`[a, b] = pair()`, `for (a of fns)`): given something not read here.
      if ((targets.get(d.name.text) ?? []).some((t) => symbolOf(t) === s)) reads.push({ bodies: [], open: true });
    }
    // A prop no value is written to, of a component the app draws (never given that prop), is never set; any other
    // member nothing writes to comes from outside the app, unread.
    out.open = reads.length ? reads.some((r) => r.open) : !(isMember(d) && written(d));
    for (const r of reads) out.bodies.push(...r.bodies);
    return out;
  };
  const bodiesOfDecl = (d, seen) => {
    if (!d || !ours(d) || seen.has(d)) return [];
    seen.add(d);
    if (isFn(d) && d.body) return [d.body];
    if (isMember(d) || isLet(d)) return fills(d).bodies;
    if ((ts.isVariableDeclaration(d) || ts.isPropertyAssignment(d) || ts.isPropertyDeclaration(d)) && d.initializer) {
      const i = d.initializer;
      if (isFn(i)) return [i.body];
      if (ts.isIdentifier(i) || ts.isPropertyAccessExpression(i)) return bodiesOf(i, seen);
    }
    if (ts.isVariableDeclaration(d) || ts.isBindingElement(d)) {
      const r = returnedTo(d, seen);
      if (r.length) return r;
    }
    if (ts.isShorthandPropertyAssignment(d)) {
      const v = checker.getShorthandAssignmentValueSymbol(d);
      return (v?.declarations ?? []).flatMap((x) => bodiesOfDecl(x, seen));
    }
    return [];
  };
  const bodiesOf = (expr, seen = new Set()) => {
    if (isFn(expr)) return [expr.body];
    if (ts.isCallExpression(expr)) {
      // What the factory returns; else (a generic passthrough, `once(keep)`) what its call signature was declared as.
      const r = returnedBy(expr, [], seen);
      if (r.length) return r;
    }
    const s = symbolOf(ts.isPropertyAccessExpression(expr) ? expr.name : expr);
    const direct = (s?.declarations ?? []).flatMap((d) => bodiesOfDecl(d, seen));
    if (direct.length) return direct;
    const sigs = checker.getTypeAtLocation(expr).getCallSignatures();
    return sigs.map((g) => g.getDeclaration()).filter((d) => d && isFn(d) && d.body && ours(d)).map((d) => d.body);
  };
  // Whether a package's declaration may run something of Solid's: Solid's own calls are told apart where they are
  // called; any other package that uses Solid (one depending on it) is not read, the rest (the DOM, pdf.js) never
  // reach it. A declaration file of the app's own declares what it cannot show: not read either.
  const usesSolid = new Map();
  const runsSolid = (d) => {
    if (fromSolid(d)) return false;
    const m = /^(.*[\\/]node_modules[\\/](?:@[^\\/]+[\\/])?[^\\/]+)[\\/]/.exec(d.getSourceFile().fileName);
    if (!m) return true;
    if (!usesSolid.has(m[1])) {
      let uses = true;
      try {
        const pj = JSON.parse(readFileSync(join(m[1], "package.json"), "utf8"));
        uses = [pj.dependencies, pj.peerDependencies, pj.optionalDependencies].some((o) => o && Object.keys(o).some((k) => k === "solid-js" || k.startsWith("@solidjs/")));
      } catch {}
      usesSolid.set(m[1], uses);
    }
    return usesSolid.get(m[1]);
  };
  // A value typed as Solid's own accessor or setter (a `<For>` item, a signal handed on): Solid's, read or set.
  const solidTyped = (at) => {
    const sigs = at ? checker.getTypeAtLocation(at).getNonNullableType().getCallSignatures() : [];
    return sigs.length > 0 && sigs.every((g) => !!g.getDeclaration() && fromSolid(g.getDeclaration()));
  };
  // Whether a function a name holds may be one the scan cannot read (`at`: where it is named): the app's declaration
  // with nothing to follow (a parameter, a member or `let` with a source unread or none), or a package's that uses Solid.
  const deciding = new Set();
  const unreadable = (s, at) => {
    if (solidTyped(at)) return false;
    const decls = s?.declarations ?? [];
    if (!decls.length) {
      const sigs = at ? checker.getTypeAtLocation(at).getNonNullableType().getCallSignatures() : [];
      return !sigs.length || sigs.some((g) => {
        const d = g.getDeclaration();
        return !d || (ours(d) ? !(isFn(d) && d.body) && !bodiesOf(at).length : runsSolid(d));
      });
    }
    return decls.some((d) => {
      if (!ours(d)) return runsSolid(d);
      if (deciding.has(d)) return false;
      deciding.add(d);
      try {
        // An overload's signature has no body: the implementation beside it does.
        if (isFn(d)) return !d.body && !decls.some((o) => isFn(o) && o.body);
        if (isMember(d) || isLet(d)) return fills(d).open;
        if (ts.isShorthandPropertyAssignment(d)) return unreadable(checker.getShorthandAssignmentValueSymbol(d), d.name);
        const i = (ts.isVariableDeclaration(d) || ts.isPropertyAssignment(d) || ts.isPropertyDeclaration(d)) && d.initializer;
        if (i && !isFn(i) && (ts.isIdentifier(i) || ts.isPropertyAccessExpression(i))) return openValue(i);
        return bodiesOfDecl(d, new Set()).length === 0;
      } finally {
        deciding.delete(d);
      }
    });
  };
  // An expression a function may be read from: what it holds, and whether it may hold one unread. Not a function
  // (`undefined`, an element): nothing, read.
  const openValue = (x) => {
    while (ts.isParenthesizedExpression(x) || ts.isAsExpression(x) || ts.isSatisfiesExpression(x) || ts.isNonNullExpression(x)) x = x.expression;
    if (isFn(x)) return false;
    if (checker.getTypeAtLocation(x).getNonNullableType().getCallSignatures().length === 0) return false;
    if (ts.isCallExpression(x)) return !solidTyped(x) && !bodiesOf(x).length;
    return unreadable(symbolOf(ts.isPropertyAccessExpression(x) ? x.name : x), x);
  };
  const readOf = (x) => ({ bodies: bodiesOf(x), open: openValue(x) });
  // What a body runs as it runs: its calls and the components it draws, not the functions it only defines (but the
  // functions `untrack` and its like run at once).
  const memo = new Map();
  let cuts = 0;
  // `hit`: the paths to a forbidden primitive; `open`: the paths to a call it could not read.
  const reach = (body, stack) => {
    if (memo.has(body)) return memo.get(body);
    if (stack.has(body)) {
      cuts++;
      return { hit: [], open: [] };
    }
    stack.add(body);
    const cutsBefore = cuts;
    const found = [];
    const open = [];
    const visit = (n, inline) => {
      if (n !== body && isFn(n) && !inline.has(n)) return;
      if (isJsxTag(n) && /^[A-Z]/.test(n.tagName.getText())) {
        // In dev every component is drawn in a root of its own: a ref may draw none, Solid's or the app's.
        found.push([`<${n.tagName.getText()}> (${loc(n)})`]);
      } else if (ts.isCallExpression(n)) {
        const callee = n.expression;
        const s = symbolOf(ts.isPropertyAccessExpression(callee) ? callee.name : callee);
        const d = s?.declarations?.[0];
        const name = callee.getText();
        if (d && fromSolid(d)) {
          const base = String(s.escapedName);
          const arg = n.arguments[0];
          const fnArg = arg && (isFn(arg) || checker.getTypeAtLocation(arg).getCallSignatures().length > 0);
          if (FORBIDDEN.has(base) || (DERIVED_WITH_FN.has(base) && fnArg)) found.push([`${name} (${loc(n)})`]);
          else if (RUNS_AT_ONCE.has(base)) for (const a of n.arguments) if (isFn(a)) inline.add(a);
        } else {
          const bodies = bodiesOf(callee);
          if (unreadable(s, callee)) open.push([`${name} (${loc(n)})`]);
          for (const b of bodies) {
            const r = reach(b, stack);
            for (const p of r.hit) found.push([`${name} (${loc(n)})`, ...p]);
            for (const p of r.open) open.push([`${name} (${loc(n)})`, ...p]);
          }
        }
      }
      ts.forEachChild(n, (c) => visit(c, inline));
    };
    visit(body, new Set());
    stack.delete(body);
    // A result cut short by a cycle is right for this walk only: kept, it would hide what the cycle's other end finds.
    const out = { hit: found, open };
    if (cuts === cutsBefore) memo.set(body, out);
    return out;
  };
  const violations = [];
  const unresolved = [];
  const rootSet = new Set(roots.map((f) => ts.sys.resolvePath(f)));
  for (const sf of program.getSourceFiles()) {
    if (sf.isDeclarationFile || !rootSet.has(ts.sys.resolvePath(sf.fileName))) continue;
    const visit = (n) => {
      if (ts.isJsxAttribute(n) && n.name.getText() === "ref" && n.initializer && ts.isJsxExpression(n.initializer) && n.initializer.expression) {
        const e = n.initializer.expression;
        const bodies = bodiesOf(e);
        // A variable the element is written into (no function at all), a signal's setter: nothing to read.
        if (openValue(e)) unresolved.push({ at: loc(n), ref: e.getText() });
        for (const b of bodies) {
          const r = reach(b, new Set());
          for (const path of r.hit) violations.push({ at: loc(n), path });
          for (const path of r.open) unresolved.push({ at: loc(n), ref: e.getText(), path });
        }
      }
      ts.forEachChild(n, visit);
    };
    visit(sf);
  }
  return { violations, unresolved };
}

/**
 * Where a component reads its props outside its own computations, as `line: the read as written`: anywhere but a
 * `createMemo`'s function and the JSX it draws (never a function in that JSX: a ref, a handler). A caller's
 * `text={shut() ? "" : words()}` is a getter that makes a memo as it is read, so a read in a ref or an effect's callback
 * throws there, though nothing in the component makes a primitive (which is all `refScope` can see). Read by syntax
 * alone, from `source`; for a component that says it keeps this, as `Words` does.
 */
export function propReadsOutside(source, component) {
  const sf = ts.createSourceFile(`${component}.tsx`, source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const fn = sf.statements.find((s) => ts.isFunctionDeclaration(s) && s.name?.text === component);
  const props = fn?.parameters[0]?.name;
  if (!fn?.body || !props || !ts.isIdentifier(props)) throw new Error(`${component}: no function of that name taking its props whole`);
  const own = (n) => {
    let jsx = false;
    for (let at = n; ; at = at.parent) {
      if (at === fn) return jsx;
      if (isFn(at)) return ts.isCallExpression(at.parent) && at.parent.arguments[0] === at && at.parent.expression.getText() === "createMemo";
      if (ts.isJsxExpression(at) || ts.isJsxSpreadAttribute(at)) jsx = true;
    }
  };
  const out = [];
  (function walk(n) {
    if (ts.isIdentifier(n) && n.text === props.text && !(ts.isPropertyAccessExpression(n.parent) && n.parent.name === n) && !own(n))
      out.push(`${sf.getLineAndCharacterOfPosition(n.getStart()).line + 1}: ${n.parent.getText().split("\n")[0]}`);
    ts.forEachChild(n, walk);
  })(fn.body);
  return out;
}

/** The refs that reach a forbidden primitive (`refScope(…).violations`). */
export const refScopeViolations = (appDir, files) => refScope(appDir, files).violations;
