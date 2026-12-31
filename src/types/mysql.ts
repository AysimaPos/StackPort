export interface MysqlSettings {
  innodbBufferPoolSize: string;
  maxConnections: number;
  innodbFlushLogAtTrxCommit: 0 | 1 | 2;
  performanceSchema: boolean;
}

export interface DatabaseInfo {
  name: string;
  sizeMb: number;
  system: boolean;
}

export interface MysqlConnection {
  host: string;
  port: number;
  user: string;
  passwordSet: boolean;
  socket: string;
  envSnippet: string;
}

/** A backend error surfaced inline in the view rather than thrown — never carries raw details. */
export interface ViewError {
  message: string;
  hint: string | null;
}

export interface MysqlView {
  installed: boolean;
  series: string | null;
  version: string | null;
  running: boolean;
  port: number;
  dataDirSize: number;
  connection: MysqlConnection;
  cnfPath: string;
  cnf: string;
  settings: MysqlSettings;
  databases: DatabaseInfo[] | null;
  /** Non-null only when `running` is true and the database listing failed; never has details. */
  databasesError: ViewError | null;
  phpmyadminUrl: string | null;
  /** The live my.cnf is newer than the mysqld that is running, so the server is still using the
   *  previous configuration. Derived from the file's mtime, which is what makes it survive a page
   *  reload — unlike `MysqlSaveResult.restartRequired`, which only means "this save needs one". */
  restartRequired: boolean;
}

export interface MysqlSaveResult {
  view: MysqlView;
  output: string;
  restartRequired: boolean;
}
