// Verifies: REQ-DB-005 REQ-DB-010
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { after, describe, it } from 'node:test';
import {
  breakingChanges,
  checkMigration,
  compareDocs,
  compareReleased,
  documentedColumns,
  runnerOnly,
  scan,
  schemaColumns,
  statements,
  stripComments,
} from './migrations.mjs';

const SCRIPT = fileURLToPath(new URL('./migrations.mjs', import.meta.url));
const ROOT = fileURLToPath(new URL('../..', import.meta.url));

describe('reading SQL', () => {
  it('drops comments but keeps quoted text', () => {
    assert.equal(stripComments("a -- note\nb /* x\ny */ c '--kept'"), "a \nb  c '--kept'");
    assert.equal(stripComments('a /* never closed'), 'a ');
    assert.equal(stripComments("'open"), "'open");
    assert.equal(stripComments('x -- to the end'), 'x ');
    assert.deepEqual(statements('CREATE  TABLE t (a);\n-- DROP TABLE t;\n ;'), [
      'CREATE TABLE t (a)',
    ]);
  });

  it('keeps quoted text and quoted names whole, doubled quotes included', () => {
    const sql = `INSERT INTO "a;b" VALUES ('it''s; -- not a comment', [x;y], \`z;\`);`;
    assert.deepEqual(statements(sql), [sql.slice(0, -1)]);
    assert.deepEqual(scan(sql).comments, []);
    assert.deepEqual(statements("SELECT 'never closed; DROP TABLE t"), [
      "SELECT 'never closed; DROP TABLE t",
    ]);
  });

  it('reads a trigger body, CASE included, as one statement', () => {
    const trigger = `CREATE TRIGGER t AFTER INSERT ON a BEGIN
      UPDATE a SET n = CASE WHEN n > 1 THEN 1 ELSE 0 END;
      DELETE FROM b;
    END; CREATE INDEX i ON a (n);`;
    const all = statements(trigger);
    assert.equal(all.length, 2);
    assert.match(all[0], /^CREATE TRIGGER t .* DELETE FROM b; END$/);
    assert.equal(all[1], 'CREATE INDEX i ON a (n)');
  });
});

describe('runnerOnly (REQ-DB-005): the runner owns the transaction', () => {
  it('names every statement that controls the transaction or the connection', () => {
    const sql = `begin; COMMIT; END TRANSACTION; ROLLBACK; SAVEPOINT s; RELEASE s;
      PRAGMA foreign_keys = OFF; VACUUM; ATTACH 'x.db' AS x; DETACH x;`;
    assert.deepEqual(
      runnerOnly(sql).map((problem) => problem.split(' ')[0]),
      [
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
      ]
    );
    assert.match(runnerOnly('COMMIT;')[0], /the runner owns the transaction/);
  });

  it('is not fooled by comments, quoted text, names or trigger bodies', () => {
    const sql = `-- COMMIT;
      /* PRAGMA foreign_keys = OFF; */
      INSERT INTO notes VALUES ('; COMMIT; PRAGMA x');
      CREATE TABLE "commit" (pragma TEXT);
      CREATE TRIGGER t AFTER INSERT ON notes BEGIN DELETE FROM notes; END;`;
    assert.deepEqual(runnerOnly(sql), []);
    const [problem] = checkMigration('0002_x.sql', 'CREATE TABLE t (a);\nCOMMIT;');
    assert.match(problem, /^0002_x\.sql: COMMIT is not allowed in a migration/);
  });
});

describe('breakingChanges (REQ-DB-005)', () => {
  it('allows what the previous release can live with', () => {
    const expand = `
      CREATE TABLE pets (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
      CREATE UNIQUE INDEX pets_by_name ON pets (name);
      CREATE INDEX sessions_by_role ON sessions (role);
      ALTER TABLE sessions ADD COLUMN label TEXT;
      ALTER TABLE sessions ADD COLUMN kind TEXT NOT NULL DEFAULT 'web';
      -- DROP TABLE sessions; is only a comment
    `;
    assert.deepEqual(breakingChanges(expand), []);
  });

  it('names every destructive or tightening statement', () => {
    const contract = `
      DROP TABLE old_sessions;
      DROP VIEW IF EXISTS "summary";
      ALTER TABLE sessions DROP COLUMN label;
      ALTER TABLE sessions RENAME TO logins;
      ALTER TABLE sessions RENAME COLUMN role TO kind;
      ALTER TABLE sessions RENAME transport TO via;
      ALTER TABLE sessions ADD COLUMN tier TEXT NOT NULL;
      CREATE UNIQUE INDEX IF NOT EXISTS one_per_user ON sessions (user_id);
    `;
    assert.deepEqual(breakingChanges(contract), [
      'drops table old_sessions',
      'drops table summary',
      'drops column sessions.label',
      'renames table sessions to logins',
      'renames column sessions.role to kind',
      'renames column sessions.transport to via',
      'adds NOT NULL column sessions.tier without a default',
      'tightens a constraint: unique index one_per_user on existing table sessions',
    ]);
  });
});

describe('checkMigration (REQ-DB-005)', () => {
  const drop = 'ALTER TABLE sessions DROP COLUMN label;';

  it('fails a breaking migration without a contract line, naming the file', () => {
    const [problem] = checkMigration('0002_drop_label.sql', drop);
    assert.match(problem, /^0002_drop_label\.sql: drops column sessions\.label; expand first/);
  });

  it('passes one whose contract line names the release and a reason', () => {
    const marked = `-- Drops the label.\n-- contract: after v1.4.0: nothing reads label since v1.4.0\n${drop}`;
    assert.deepEqual(checkMigration('0002_drop_label.sql', marked), []);
    assert.deepEqual(checkMigration('0003_add.sql', 'ALTER TABLE s ADD COLUMN x TEXT;'), []);
  });

  it('fails every near miss of the contract line, and a marker that is not a line comment', () => {
    for (const line of [
      '-- contract: not needed',
      '-- contract: v1.4.0 stopped reading label',
      '-- contract: see the 2.0 docs',
      '-- contract: after 1.4.0: no v',
      '-- contract: after v1.4: two parts',
      '-- contract: after v01.4.0: leading zero',
      '-- contract: after v1.4.0 no colon',
      '-- contract: after v1.4.0:',
      '-- contract: after v1.4.0:    ',
      '--contract: after v1.4.0: no space',
      '-- CONTRACT: after v1.4.0: shouting',
      '-- contract:  after v1.4.0: two spaces',
    ]) {
      const [problem] = checkMigration('0002_drop_label.sql', `${line}\n${drop}`);
      assert.match(
        problem ?? '',
        /the contract line must read `-- contract: after vX\.Y\.Z: <reason>`/,
        line
      );
    }
    for (const hidden of [
      `/*\n-- contract: after v1.4.0: in a block comment\n*/`,
      `INSERT INTO t VALUES ('\n-- contract: after v1.4.0: in quoted text\n');`,
    ]) {
      const [problem] = checkMigration('0002_drop_label.sql', `${hidden}\n${drop}`);
      assert.match(problem ?? '', /expand first/, hidden);
    }
  });
});

describe('compareReleased (REQ-DB-005)', () => {
  it('fails a released migration that was changed or removed, and allows a new one', () => {
    const base = { '0001_a.sql': 'CREATE TABLE a (x);', '0002_b.sql': 'CREATE TABLE b (x);' };
    const tree = { '0001_a.sql': 'CREATE TABLE a (y);', '0003_c.sql': 'CREATE TABLE c (x);' };
    assert.deepEqual(compareReleased(base, tree), [
      '0001_a.sql: shipped migration was changed; fix forward instead',
      '0002_b.sql: shipped migration was removed; fix forward instead',
    ]);
    assert.deepEqual(compareReleased(base, { ...base }), []);
  });
});

const SCHEMA = `-- header
CREATE TABLE sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    "user_id" TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('a', 'b')),
    PRIMARY KEY (id),
    UNIQUE (user_id, role)
);

CREATE INDEX sessions_by_user ON sessions (user_id);
`;

const DOC = `# Playbook

## What is stored

| Table      | Column    | Purpose      | Kept until   |
| :--------- | :-------- | :----------- | :----------- |
| \`sessions\` | \`id\`      | names it     | it ends      |
| sessions   | user_id   | whose        | it ends      |
| sessions   | gone      | was          | never        |
| sessions   | role      |              | it ends      |

## Where it lives

| Part | Place |
| :--- | :---- |
| x    | y     |
`;

describe('every stored column is documented (REQ-DB-010)', () => {
  it('reads the columns of each table, not its constraints', () => {
    assert.deepEqual(schemaColumns(SCHEMA), { sessions: ['id', 'user_id', 'role'] });
  });

  it('reads only the What is stored table', () => {
    assert.deepEqual(
      documentedColumns(DOC).map((row) => `${row.table}.${row.column}`),
      ['sessions.id', 'sessions.user_id', 'sessions.gone', 'sessions.role']
    );
    assert.deepEqual(documentedColumns('# nothing here'), []);
  });

  it('fails an undocumented column, a documented one that is gone, and a row with no purpose', () => {
    const tables = { ...schemaColumns(SCHEMA), devices: ['token'] };
    assert.deepEqual(compareDocs(tables, documentedColumns(DOC)), [
      'devices.token is in apps/api/schema.sql but not listed in "What is stored" (docs/PERSISTENCE.md)',
      'sessions.gone is listed in docs/PERSISTENCE.md but not in apps/api/schema.sql',
      'sessions.role: give its purpose and how long it is kept (docs/PERSISTENCE.md)',
    ]);
  });

  it('holds for the committed schema and playbook', () => {
    const read = (path) => readFileSync(`${ROOT}/${path}`, 'utf8');
    const problems = compareDocs(
      schemaColumns(read('apps/api/schema.sql')),
      documentedColumns(read('docs/PERSISTENCE.md'))
    );
    assert.deepEqual(problems, []);
  });
});

describe('the command', () => {
  it('passes on this repository and says what it compared', () => {
    const run = spawnSync('node', [SCRIPT], { cwd: ROOT, encoding: 'utf8' });
    assert.equal(run.status, 0, run.stderr);
    assert.match(
      run.stdout,
      /migrations: \d+ migration\(s\) expand-only, every stored column documented/
    );
  });

  it('compares with a base that has no migrations', () => {
    const run = spawnSync('node', [SCRIPT, '--base', 'HEAD~100000'], {
      cwd: ROOT,
      encoding: 'utf8',
    });
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.stdout, /HEAD~100000 has no migrations, so none is shipped yet/);
  });
});

/** A scratch repository with the files the command reads, on branch `dev`. */
function scratch() {
  const dir = mkdtempSync(join(tmpdir(), 'tran-migrations-'));
  after(() => rmSync(dir, { recursive: true, force: true }));
  const git = (...args) =>
    execFileSync(
      'git',
      [
        '-c',
        'core.hooksPath=/dev/null',
        '-c',
        'commit.gpgsign=false',
        '-c',
        'tag.gpgsign=false',
        ...args,
      ],
      {
        cwd: dir,
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'pipe'],
        env: {
          ...process.env,
          GIT_AUTHOR_NAME: 't',
          GIT_AUTHOR_EMAIL: 't@example.invalid',
          GIT_COMMITTER_NAME: 't',
          GIT_COMMITTER_EMAIL: 't@example.invalid',
        },
      }
    ).trim();
  const write = (path, text) => {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    writeFileSync(join(dir, path), text);
  };
  const migration = (name, text) => write(`apps/api/migrations/${name}`, text);
  const commit = (message) => {
    git('add', '-A');
    git('commit', '-q', '--allow-empty', '-m', message);
  };
  /** Moves `origin/dev` to HEAD, as a push does. */
  const push = () => git('update-ref', 'refs/remotes/origin/dev', 'HEAD');
  /** The command in this repository, with only the CI variables in `env`. */
  const check = (env = {}) => {
    const clean = { ...process.env, ...env };
    for (const name of ['GITHUB_BASE_REF', 'MIGRATIONS_BASE'])
      if (!(name in env)) delete clean[name];
    const run = spawnSync('node', [SCRIPT], { cwd: dir, encoding: 'utf8', env: clean });
    return { status: run.status, out: run.stdout + run.stderr };
  };
  git('init', '-q', '-b', 'dev');
  write('apps/api/schema.sql', '');
  write('docs/PERSISTENCE.md', '# Playbook\n');
  migration('0001_a.sql', 'CREATE TABLE a (x);\n');
  commit('one');
  return { dir, git, migration, commit, push, check };
}

describe('shipped migrations never change (REQ-DB-005)', () => {
  it('before the first tag, a pull request may add but not change what its base branch has', () => {
    const repo = scratch();
    repo.push();
    repo.git('checkout', '-q', '-b', 'feature');
    repo.migration('0002_b.sql', 'CREATE TABLE b (x);\n');
    repo.commit('two');
    const pr = { GITHUB_BASE_REF: 'dev' };
    let run = repo.check(pr);
    assert.equal(run.status, 0, run.out);
    assert.match(run.out, /shipped means present at where HEAD left origin\/dev/);

    repo.migration('0002_b.sql', 'CREATE TABLE b (y);\n');
    repo.commit('fix two before it ships');
    assert.equal(repo.check(pr).status, 0, 'not on dev yet, so it may change');

    repo.migration('0001_a.sql', 'CREATE TABLE a (y);\n');
    run = repo.check(pr);
    assert.equal(run.status, 1);
    assert.match(run.out, /0001_a\.sql: shipped migration was changed; fix forward instead/);
    repo.git('checkout', '-q', '--', 'apps/api/migrations/0001_a.sql');

    unlinkSync(join(repo.dir, 'apps/api/migrations/0001_a.sql'));
    run = repo.check(pr);
    assert.equal(run.status, 1);
    assert.match(run.out, /0001_a\.sql: shipped migration was removed/);
  });

  it('on dev itself, compares with the commit before the push, or with the parent', () => {
    const repo = scratch();
    repo.migration('0001_a.sql', 'CREATE TABLE a (edited);\n');
    repo.commit('edit a shipped migration');
    repo.push();
    let run = repo.check();
    assert.equal(run.status, 1, 'HEAD is on origin/dev: compared with its parent');
    assert.match(run.out, /the parent of HEAD, which is already on origin\/dev/);
    assert.match(run.out, /0001_a\.sql: shipped migration was changed/);

    const before = repo.git('rev-parse', 'HEAD~1');
    repo.commit('an unrelated commit pushed with it');
    repo.push();
    assert.equal(repo.check().status, 0, 'the parent alone misses the first commit of the push');
    run = repo.check({ MIGRATIONS_BASE: before });
    assert.equal(run.status, 1, 'the pushed range catches it');
    assert.match(run.out, /the commit before this push/);
    assert.equal(
      repo.check({ MIGRATIONS_BASE: '0'.repeat(40) }).status,
      0,
      'a new branch has no before'
    );
    assert.equal(
      repo.check({ MIGRATIONS_BASE: 'f'.repeat(40) }).status,
      0,
      'an unknown commit is ignored'
    );

    repo.migration('0002_b.sql', 'CREATE TABLE b (x);\n');
    repo.commit('add a migration');
    repo.push();
    assert.equal(repo.check().status, 0, 'adding one is always allowed');
  });

  it('after the first tag, compares with the last release tag', () => {
    const repo = scratch();
    repo.git('tag', 'v0.1.0');
    repo.migration('0002_b.sql', 'CREATE TABLE b (x);\n');
    repo.commit('two');
    repo.push();
    repo.migration('0002_b.sql', 'CREATE TABLE b (y);\n');
    repo.commit('fix two before it is released');
    repo.push();
    let run = repo.check();
    assert.equal(run.status, 0, run.out);
    assert.match(run.out, /shipped means present at the last release tag v0\.1\.0/);
    repo.migration('0001_a.sql', 'CREATE TABLE a (y);\n');
    run = repo.check();
    assert.equal(run.status, 1);
    assert.match(run.out, /0001_a\.sql: shipped migration was changed/);
  });

  it('says so when there is nothing to compare with', () => {
    const repo = scratch();
    let run = repo.check();
    assert.equal(run.status, 0, run.out);
    assert.match(
      run.out,
      /nothing shipped to compare with \(no release tag and no origin\/dev to compare with\)/
    );
    repo.push();
    run = repo.check();
    assert.match(
      run.out,
      /nothing shipped to compare with \(HEAD is the first commit of origin\/dev\)/
    );
  });
});
