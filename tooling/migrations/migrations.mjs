#!/usr/bin/env node
/**
 * A migration never breaks the version that is still running (spec 030 REQ-DB-005, ADR-0049), and
 * the database holds nothing undocumented (REQ-DB-010). Fails when a file in `apps/api/migrations/`
 * drops or renames a table or column, adds a NOT NULL column without a default, or tightens a
 * constraint on an existing table (a unique index), unless the file carries the line
 * `-- contract: after vX.Y.Z: <reason>` naming the release that stopped using the old shape; when a
 * file controls the transaction or the connection (`BEGIN`, `COMMIT`, `END`, `ROLLBACK`,
 * `SAVEPOINT`, `RELEASE`, `PRAGMA`, `VACUUM`, `ATTACH`, `DETACH`: the runner owns those); when a
 * shipped migration was changed or removed; and when `apps/api/schema.sql` has a column that the
 * "What is stored" table of `docs/PERSISTENCE.md` does not list (or the table lists one it lacks).
 * Plain Node, no dependencies.
 *
 * Shipped means present at the base ([`shippedBase`]): the last `v*` tag once there is one; before
 * the first tag, what is already on the shared branch (`origin/dev`, or a pull request's base).
 *
 *   pnpm migrations:check [--base <git ref>]   compare with <ref> instead
 */
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

export const MIGRATIONS_DIR = 'apps/api/migrations';
export const SCHEMA = 'apps/api/schema.sql';
export const DOC = 'docs/PERSISTENCE.md';
/** The shared branch before the first release tag (the repo's single source of truth). */
export const UPSTREAM = 'origin/dev';
/** A line comment that means to be a contract marker, well formed or not. */
const MARKER = /^--\s*contract\s*:/i;
/** The one accepted form: the release that stopped using the old shape, then the reason. */
const CONTRACT = /^-- contract: after v(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*): \S.*$/;
const CONTRACT_FORM = '`-- contract: after vX.Y.Z: <reason>`';
/** Statements only the runner may run: it owns the transaction and the connection's settings. */
const RUNNER_ONLY = new Set([
  'BEGIN',
  'COMMIT',
  'END',
  'ROLLBACK',
  'SAVEPOINT',
  'RELEASE',
  'PRAGMA',
  'VACUUM',
  'ATTACH',
  'DETACH',
]);

/** `sql` without `--` and `/* *\/` comments; quoted text is kept as it is. */
export function stripComments(sql) {
  return scan(sql)
    .tokens.map((token) => token.text)
    .join('');
}

/** The end of the quoted text that opens at `start` (a doubled closing quote is part of it). */
function quoteEnd(sql, start, close) {
  let at = start + 1;
  for (;;) {
    const end = sql.indexOf(close, at);
    if (end === -1) return sql.length;
    if (close === ']' || sql[end + 1] !== close) return end + 1;
    at = end + 2;
  }
}

const CLOSING = { "'": "'", '"': '"', '`': '`', '[': ']' };

/**
 * `sql` as tokens (`word`, `quoted`, `space`, `other`) and its comments. Quoted text and quoted
 * names are one token each, so nothing inside them is read as a keyword, a `;` or a comment.
 */
export function scan(sql) {
  const tokens = [];
  const comments = [];
  let i = 0;
  while (i < sql.length) {
    const [c, next] = [sql[i], sql[i + 1]];
    let end;
    if (c in CLOSING) {
      end = quoteEnd(sql, i, CLOSING[c]);
      tokens.push({ kind: 'quoted', text: sql.slice(i, end) });
    } else if (c === '-' && next === '-') {
      const newline = sql.indexOf('\n', i);
      end = newline === -1 ? sql.length : newline;
      comments.push(sql.slice(i, end).trimEnd());
    } else if (c === '/' && next === '*') {
      const close = sql.indexOf('*/', i + 2);
      end = close === -1 ? sql.length : close + 2;
    } else {
      const kind = /\s/.test(c) ? 'space' : /[\w$]/.test(c) ? 'word' : 'other';
      const run = kind === 'other' ? /[^]/y : kind === 'space' ? /\s+/y : /[\w$]+/y;
      run.lastIndex = i;
      end = i + run.exec(sql)[0].length;
      tokens.push({ kind, text: sql.slice(i, end) });
    }
    i = end;
  }
  return { tokens, comments };
}

/**
 * The statements of `sql`, each as its tokens. A `;` inside a trigger body (`CREATE TRIGGER …
 * BEGIN … END`) does not end the statement; `CASE … END` inside the body is followed.
 */
function split(sql) {
  const all = [];
  let current = [];
  let [body, cases] = [false, 0];
  const opensTrigger = () => {
    const words = current.filter((t) => t.kind === 'word').map((t) => t.text.toUpperCase());
    return words[0] === 'CREATE' && words.includes('TRIGGER');
  };
  for (const token of scan(sql).tokens) {
    const word = token.kind === 'word' ? token.text.toUpperCase() : '';
    if (word === 'BEGIN' && !body && opensTrigger()) body = true;
    else if (body && word === 'CASE') cases++;
    else if (body && word === 'END') {
      if (cases) cases--;
      else body = false;
    }
    if (token.text === ';' && !body) {
      all.push(current);
      current = [];
    } else current.push(token);
  }
  return [...all, current].filter((tokens) => tokens.some((token) => token.kind !== 'space'));
}

/** The statements of `sql`, comments removed and whitespace collapsed. */
export function statements(sql) {
  return split(sql).map((tokens) =>
    tokens
      .map((token) => (token.kind === 'space' ? ' ' : token.text))
      .join('')
      .trim()
  );
}

const IDENT = String.raw`["\`\[]?(\w+)["\`\]]?`;
const DETECTORS = [
  [
    new RegExp(String.raw`^DROP (?:TABLE|VIEW) (?:IF EXISTS )?${IDENT}`, 'i'),
    (m) => `drops table ${m[1]}`,
  ],
  [
    new RegExp(String.raw`^ALTER TABLE ${IDENT} DROP (?:COLUMN )?${IDENT}`, 'i'),
    (m) => `drops column ${m[1]}.${m[2]}`,
  ],
  [
    new RegExp(String.raw`^ALTER TABLE ${IDENT} RENAME TO ${IDENT}`, 'i'),
    (m) => `renames table ${m[1]} to ${m[2]}`,
  ],
  [
    new RegExp(String.raw`^ALTER TABLE ${IDENT} RENAME (?:COLUMN )?${IDENT} TO ${IDENT}`, 'i'),
    (m) => `renames column ${m[1]}.${m[2]} to ${m[3]}`,
  ],
  [
    new RegExp(String.raw`^ALTER TABLE ${IDENT} ADD (?:COLUMN )?${IDENT} (.*)$`, 'i'),
    (m) =>
      /\bNOT NULL\b/i.test(m[3]) && !/\bDEFAULT\b/i.test(m[3])
        ? `adds NOT NULL column ${m[1]}.${m[2]} without a default`
        : undefined,
  ],
];

/** What in one migration breaks the previous release's code; tables it creates itself are new. */
export function breakingChanges(sql) {
  const all = statements(sql);
  const created = new Set(
    all
      .map(
        (s) => s.match(new RegExp(String.raw`^CREATE TABLE (?:IF NOT EXISTS )?${IDENT}`, 'i'))?.[1]
      )
      .filter(Boolean)
      .map((name) => name.toLowerCase())
  );
  const problems = [];
  for (const statement of all) {
    for (const [pattern, describe] of DETECTORS) {
      const match = statement.match(pattern);
      const problem = match && describe(match);
      if (problem) problems.push(problem);
    }
    const unique = statement.match(
      new RegExp(String.raw`^CREATE UNIQUE INDEX (?:IF NOT EXISTS )?${IDENT} ON ${IDENT}`, 'i')
    );
    if (unique && !created.has(unique[2].toLowerCase()))
      problems.push(
        `tightens a constraint: unique index ${unique[1]} on existing table ${unique[2]}`
      );
  }
  return problems;
}

/** Statements that would take the transaction or the connection away from the runner. */
export function runnerOnly(sql) {
  return split(sql)
    .map((tokens) => tokens.find((token) => token.kind === 'word')?.text.toUpperCase())
    .filter((word) => RUNNER_ONLY.has(word))
    .map(
      (word) =>
        `${word} is not allowed in a migration: the runner owns the transaction and the connection`
    );
}

/** The problems of one migration file, given its name and text. */
export function checkMigration(name, sql) {
  const problems = runnerOnly(sql);
  const breaking = breakingChanges(sql);
  if (breaking.length) {
    const markers = scan(sql).comments.filter((comment) => MARKER.test(comment));
    const fix = markers.length
      ? `the contract line must read ${CONTRACT_FORM}`
      : `expand first; contract later with ${CONTRACT_FORM}`;
    if (!markers.some((marker) => CONTRACT.test(marker)))
      problems.push(...breaking.map((p) => `${p}; ${fix}`));
  }
  return problems.map((problem) => `${name}: ${problem}`);
}

/** Shipped migrations (`{ name: text }` at the base) changed or removed in the tree. */
export function compareReleased(base, tree) {
  const problems = [];
  for (const [name, text] of Object.entries(base)) {
    if (!(name in tree))
      problems.push(`${name}: shipped migration was removed; fix forward instead`);
    else if (tree[name] !== text)
      problems.push(`${name}: shipped migration was changed; fix forward instead`);
  }
  return problems;
}

/** The items of a parenthesised list, split on top-level commas. */
function items(body) {
  const parts = [];
  let [depth, start] = [0, 0];
  for (let i = 0; i < body.length; i++) {
    if (body[i] === '(') depth++;
    else if (body[i] === ')') depth--;
    else if (body[i] === ',' && depth === 0) {
      parts.push(body.slice(start, i));
      start = i + 1;
    }
  }
  return [...parts, body.slice(start)].map((part) => part.trim());
}

const CONSTRAINT = /^(PRIMARY|UNIQUE|CHECK|FOREIGN|CONSTRAINT)\b/i;

/** `{ table: [columns] }` of every CREATE TABLE in `sql`. */
export function schemaColumns(sql) {
  const tables = {};
  for (const statement of statements(sql)) {
    const head = statement.match(
      new RegExp(String.raw`^CREATE TABLE (?:IF NOT EXISTS )?${IDENT} \(`, 'i')
    );
    if (!head) continue;
    const body = statement.slice(head[0].length, statement.lastIndexOf(')'));
    tables[head[1]] = items(body)
      .filter((item) => !CONSTRAINT.test(item))
      .map((item) => item.match(new RegExp(`^${IDENT}`))[1]);
  }
  return tables;
}

/** The rows of the "What is stored" table: `{ table, column, purpose, kept }`. */
export function documentedColumns(markdown) {
  const section = markdown.split(/^## /m).find((part) => part.startsWith('What is stored'));
  if (!section) return [];
  return section
    .split('\n')
    .filter((line) => line.startsWith('|'))
    .map((line) =>
      line
        .split('|')
        .slice(1, -1)
        .map((cell) => cell.trim().replace(/`/g, ''))
    )
    .filter(([table]) => table && table !== 'Table' && !/^:?-+:?$/.test(table))
    .map(([table, column, purpose, kept]) => ({ table, column, purpose, kept }));
}

/** Both directions, and every row says why the column exists and how long it is kept. */
export function compareDocs(tables, rows) {
  const problems = [];
  const listed = new Set(rows.map((row) => `${row.table}.${row.column}`));
  const inSchema = new Set(
    Object.entries(tables).flatMap(([t, columns]) => columns.map((c) => `${t}.${c}`))
  );
  for (const column of inSchema)
    if (!listed.has(column))
      problems.push(`${column} is in ${SCHEMA} but not listed in "What is stored" (${DOC})`);
  for (const row of rows) {
    const column = `${row.table}.${row.column}`;
    if (!inSchema.has(column)) problems.push(`${column} is listed in ${DOC} but not in ${SCHEMA}`);
    else if (!row.purpose || !row.kept)
      problems.push(`${column}: give its purpose and how long it is kept (${DOC})`);
  }
  return problems;
}

/** `git <args>` in `root`, trimmed, or `undefined` when git fails (no repository, unknown ref). */
function git(root, args) {
  try {
    return execFileSync('git', args, {
      cwd: root,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
    }).trim();
  } catch {
    return undefined;
  }
}

/** The commit `ref` names, or `undefined`. */
function commit(root, ref) {
  return git(root, ['rev-parse', '--verify', '--quiet', `${ref}^{commit}`]);
}

/** The last release tag, or `undefined` before the first release. */
export function lastTag(root) {
  return git(root, ['describe', '--tags', '--abbrev=0', '--match', 'v*']);
}

/**
 * What counts as shipped: `{ base, why }`, or `{ why }` alone when nothing can be compared.
 *
 * 1. The last `v*` tag, once there is one: a migration added since may still change before it is
 *    released.
 * 2. Before the first tag, what the shared branch already has. `MIGRATIONS_BASE` (CI sets it to the
 *    commit before a push) names it when it is a commit; otherwise the branch is
 *    `origin/$GITHUB_BASE_REF` on a pull request, else `origin/dev`, and the base is where HEAD
 *    left it; when HEAD is already on it (a push to dev, or a clean local dev), the parent of HEAD.
 */
export function shippedBase(root, env = process.env) {
  const tag = lastTag(root);
  if (tag) return { base: tag, why: `the last release tag ${tag}` };
  const pushed = env.MIGRATIONS_BASE?.trim();
  const before = pushed && !/^0+$/.test(pushed) ? commit(root, pushed) : undefined;
  if (before) return { base: before, why: `${pushed.slice(0, 12)}, the commit before this push` };
  const upstream = env.GITHUB_BASE_REF ? `origin/${env.GITHUB_BASE_REF}` : UPSTREAM;
  if (!commit(root, upstream)) return { why: `no release tag and no ${upstream} to compare with` };
  const fork = git(root, ['merge-base', 'HEAD', upstream]);
  if (fork && fork !== commit(root, 'HEAD'))
    return { base: fork, why: `where HEAD left ${upstream}` };
  const parent = commit(root, 'HEAD^');
  if (parent) return { base: parent, why: `the parent of HEAD, which is already on ${upstream}` };
  return { why: `HEAD is the first commit of ${upstream}` };
}

/** `{ name: text }` of the migrations at `base`, or `undefined` when it has none. */
function shippedMigrations(root, base) {
  const listed = git(root, ['ls-tree', '--name-only', `${base}:${MIGRATIONS_DIR}`]);
  if (listed === undefined) return undefined;
  const names = listed.split('\n').filter((name) => name.endsWith('.sql'));
  return Object.fromEntries(
    names.map((name) => [
      name,
      execFileSync('git', ['show', `${base}:${MIGRATIONS_DIR}/${name}`], {
        cwd: root,
        encoding: 'utf8',
      }),
    ])
  );
}

export function main(root, argv, env = process.env) {
  const read = (path) => readFileSync(join(root, path), 'utf8');
  const names = readdirSync(join(root, MIGRATIONS_DIR)).filter((name) => name.endsWith('.sql'));
  const tree = Object.fromEntries(names.map((name) => [name, read(`${MIGRATIONS_DIR}/${name}`)]));
  const problems = Object.entries(tree).flatMap(([name, sql]) => checkMigration(name, sql));
  problems.push(...compareDocs(schemaColumns(read(SCHEMA)), documentedColumns(read(DOC))));

  const at = argv.indexOf('--base');
  const { base, why } =
    at === -1 ? shippedBase(root, env) : { base: argv[at + 1], why: argv[at + 1] };
  const shipped = base && shippedMigrations(root, base);
  if (!base)
    console.log(
      `migrations: nothing shipped to compare with (${why}), so any migration may still change`
    );
  else if (!shipped) console.log(`migrations: ${why} has no migrations, so none is shipped yet`);
  else {
    console.log(`migrations: shipped means present at ${why}`);
    problems.push(...compareReleased(shipped, tree));
  }

  for (const problem of problems) console.error(`✗ ${problem}`);
  if (problems.length) {
    console.error(`migrations: ${problems.length} problem(s); see docs/PERSISTENCE.md`);
    return 1;
  }
  console.log(
    `migrations: ${names.length} migration(s) expand-only, every stored column documented`
  );
  return 0;
}

// realpath: a symlinked path (macOS /var -> /private/var) must still count as running this file.
if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  try {
    process.exitCode = main(process.cwd(), process.argv.slice(2));
  } catch (error) {
    console.error(`migrations: ${error.message}`);
    process.exitCode = 1;
  }
}
