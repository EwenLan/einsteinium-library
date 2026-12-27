export type UserRole = "admin" | "librarian" | "book_manager" | "reader";
export type UserStatus = "active" | "disabled";

export interface User {
  id: string;
  username: string;
  display_name: string;
  user_code: string | null;
  tags: UserRole[];
  status: UserStatus;
  created_at: string;
  last_login_at: string | null;
}

export interface AuthResponse {
  user: User;
  csrf_token: string;
}

export interface BookLookup {
  isbn13: string;
  title: string;
  subtitle: string | null;
  authors: string[];
  publisher: string | null;
  published_year: number | null;
  pages: number | null;
  price: string | null;
  summary: string | null;
  cover_url: string | null;
  source: string;
  cached: boolean;
  stale: boolean;
}

export interface BookRecord {
  id: string;
  isbn13: string;
  title: string;
  subtitle: string | null;
  authors: string[];
  tags: string[];
  publisher: string | null;
  published_year: number | null;
  pages: number | null;
  price: string | null;
  summary: string | null;
  cover_url: string | null;
  source: string;
  status: "active" | "withdrawn";
  total_copies: number;
  borrowed_copies: number;
  available_copies: number;
  reserved_copies: number;
  created_at: string;
  updated_at: string;
}

export interface LoanRecord {
  id: string;
  book_id: string;
  item_id: string | null;
  borrower_name: string;
  borrowed_at: string;
  due_at: string;
  returned_at: string | null;
  status: "active" | "returned";
}

export interface ReservationRecord {
  id: string;
  book_id: string;
  holder_name: string;
  reserved_at: string;
  released_at: string | null;
  status: "active" | "released";
}

export interface BookListItem extends BookRecord {
  available: boolean;
  active_loans: LoanRecord[];
  active_reservations: ReservationRecord[];
}

export interface BookListResponse {
  items: BookListItem[];
}

export interface CreateBookResponse {
  created: boolean;
  added_copy: boolean;
  book: BookRecord;
}

export const ROLE_LABELS: Record<UserRole, string> = {
  admin: "系统管理员",
  librarian: "图书馆员",
  book_manager: "图书管理员",
  reader: "读者",
};

export function hasTag(tags: UserRole[], tag: UserRole): boolean {
  return tags.includes(tag);
}

export function canManageUsers(tags: UserRole[]): boolean {
  return tags.includes("admin");
}

export function canAcquire(tags: UserRole[]): boolean {
  return tags.includes("librarian");
}

export function canEditBooks(tags: UserRole[]): boolean {
  return tags.includes("librarian");
}

export function canManageLoans(tags: UserRole[]): boolean {
  return tags.includes("book_manager");
}

export function canExport(tags: UserRole[]): boolean {
  return tags.includes("librarian") || tags.includes("book_manager");
}

export function canQuery(tags: UserRole[]): boolean {
  return (
    tags.includes("librarian") ||
    tags.includes("book_manager") ||
    tags.includes("reader")
  );
}

export function canViewLoanDetails(tags: UserRole[]): boolean {
  return tags.includes("librarian") || tags.includes("book_manager");
}

export interface HealthResponse {
  status: string;
  version: string;
  providers: string[];
  https_enabled: boolean;
  proxy_configured: boolean;
  lan_url: string;
}

export interface ProblemDetails {
  type?: string;
  title?: string;
  status?: number;
  code?: string;
  detail?: string;
}

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
  }
}

let csrfToken: string | null = null;

function rememberCsrf(response: AuthResponse): AuthResponse {
  csrfToken = response.csrf_token;
  return response;
}

export function clearCsrf(): void {
  csrfToken = null;
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const method = (init?.method ?? "GET").toUpperCase();
  const headers = new Headers(init?.headers);
  headers.set("Accept", "application/json");
  if (csrfToken && !["GET", "HEAD", "OPTIONS"].includes(method)) {
    headers.set("X-CSRF-Token", csrfToken);
  }

  const response = await fetch(path, { ...init, headers });

  if (!response.ok) {
    let problem: ProblemDetails = {};
    try {
      problem = (await response.json()) as ProblemDetails;
    } catch {
      // 非 JSON 错误响应（网关/代理）时保留 HTTP 状态。
    }
    if (response.status === 401) {
      csrfToken = null;
    }
    throw new ApiError(
      response.status,
      problem.code ?? `HTTP_${response.status}`,
      problem.detail ?? problem.title ?? `请求失败（HTTP ${response.status}）`,
    );
  }

  if (response.status === 204) {
    return undefined as T;
  }
  return (await response.json()) as T;
}

function jsonBody(body: unknown, idempotencyKey?: string): RequestInit {
  return {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      ...(idempotencyKey ? { "Idempotency-Key": idempotencyKey } : {}),
    },
    body: JSON.stringify(body),
  };
}

function newIdempotencyKey(): string {
  return crypto.randomUUID();
}

export async function login(
  username: string,
  password: string,
): Promise<AuthResponse> {
  const response = await request<AuthResponse>(
    "/api/v1/auth/login",
    jsonBody({ username, password }),
  );
  return rememberCsrf(response);
}

export async function getMe(): Promise<AuthResponse> {
  const response = await request<AuthResponse>("/api/v1/auth/me");
  return rememberCsrf(response);
}

export async function logout(): Promise<void> {
  try {
    await request<void>("/api/v1/auth/logout", { method: "POST" });
  } finally {
    clearCsrf();
  }
}

export async function changePassword(
  currentPassword: string,
  newPassword: string,
): Promise<void> {
  try {
    await request<void>(
      "/api/v1/auth/password",
      jsonBody({ current_password: currentPassword, new_password: newPassword }),
    );
  } finally {
    clearCsrf();
  }
}

export function listUsers(): Promise<{ items: User[] }> {
  return request<{ items: User[] }>("/api/v1/users");
}

export function createUser(input: {
  username: string;
  display_name: string;
  password: string;
  tags: UserRole[];
}): Promise<User> {
  return request<User>("/api/v1/users", jsonBody(input));
}

export function updateUser(
  id: string,
  input: {
    display_name?: string;
    status?: UserStatus;
    password?: string;
    tags?: UserRole[];
  },
): Promise<User> {
  return request<User>(`/api/v1/users/${encodeURIComponent(id)}`, {
    method: "PATCH",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(input),
  });
}

export function deleteUser(id: string): Promise<void> {
  return request<void>(`/api/v1/users/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export function lookupIsbn(isbn: string): Promise<BookLookup> {
  return request<BookLookup>(`/api/v1/metadata/isbn/${encodeURIComponent(isbn)}`);
}

export function createBookFromIsbn(
  isbn: string,
  addCopy = false,
): Promise<CreateBookResponse> {
  return request<CreateBookResponse>(
    "/api/v1/books/from-isbn",
    jsonBody({ isbn, add_copy: addCopy }),
  );
}

export function addBookCopy(bookId: string): Promise<BookRecord> {
  return request<BookRecord>(
    `/api/v1/books/${encodeURIComponent(bookId)}/copies`,
    { method: "POST" },
  );
}

export function removeBookCopy(bookId: string): Promise<BookRecord> {
  return request<BookRecord>(
    `/api/v1/books/${encodeURIComponent(bookId)}/copies`,
    { method: "DELETE" },
  );
}

export function withdrawBook(bookId: string): Promise<void> {
  return request<void>(`/api/v1/books/${encodeURIComponent(bookId)}`, {
    method: "DELETE",
  });
}

export function listBooks(
  query = "",
  limit = 50,
  tag = "",
): Promise<BookListResponse> {
  const params = new URLSearchParams({ limit: String(limit) });
  if (query.trim()) {
    params.set("q", query.trim());
  }
  if (tag.trim()) {
    params.set("tag", tag.trim());
  }
  return request<BookListResponse>(`/api/v1/books?${params.toString()}`);
}

export function listTags(): Promise<{ items: string[] }> {
  return request<{ items: string[] }>("/api/v1/tags");
}

export interface BookUpdate {
  title?: string;
  subtitle?: string | null;
  authors?: string[];
  publisher?: string | null;
  published_year?: number | null;
  pages?: number | null;
  price?: string | null;
  summary?: string | null;
  tags?: string[];
}

export function updateBook(id: string, input: BookUpdate): Promise<BookRecord> {
  return request<BookRecord>(`/api/v1/books/${encodeURIComponent(id)}`, {
    method: "PATCH",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(input),
  });
}


export interface JobSubmitted {
  job_id: string;
  events_url: string;
  download_url: string;
}

export interface JobProgress {
  current: number;
  total: number;
}

export interface JobUpdate {
  state: "queued" | "running" | "succeeded" | "failed" | "cancelled";
  progress: JobProgress | null;
  result: Record<string, unknown> | null;
  error: { code: string; message: string } | null;
}

export function submitExportJob(): Promise<JobSubmitted> {
  return request<JobSubmitted>("/api/v1/jobs/export", jsonBody({}));
}

export function subscribeJob(
  eventsUrl: string,
  onUpdate: (update: JobUpdate) => void,
): EventSource {
  const source = new EventSource(eventsUrl);
  const handle = (event: MessageEvent<string>) => {
    try {
      onUpdate(JSON.parse(event.data) as JobUpdate);
    } catch {
      // 忽略无法解析的事件；SSE 会在服务端重发快照时自愈。
    }
  };
  source.addEventListener("snapshot", handle as EventListener);
  source.addEventListener("job", handle as EventListener);
  return source;
}

export async function downloadJobArtifact(url: string): Promise<Blob> {
  const response = await fetch(url, { headers: { Accept: "*/*" } });
  if (!response.ok) {
    let detail = `HTTP ${response.status}`;
    try {
      const body = (await response.json()) as ProblemDetails;
      detail = body.detail ?? body.title ?? detail;
    } catch {
      // ignore non-JSON
    }
    throw new ApiError(response.status, "JOB_DOWNLOAD_FAILED", detail);
  }
  return response.blob();
}

export async function downloadBooksExport(): Promise<Blob> {
  const response = await fetch("/api/v1/books/export.xlsx");
  if (!response.ok) {
    let detail = `HTTP ${response.status}`;
    try {
      const body = (await response.json()) as ProblemDetails;
      detail = body.detail ?? body.title ?? detail;
    } catch {
      // ignore non-JSON
    }
    throw new ApiError(response.status, "EXPORT_FAILED", detail);
  }
  return response.blob();
}

export function borrowBook(input: {
  bookId: string;
  borrowerName: string;
}): Promise<LoanRecord> {
  return request<LoanRecord>(
    "/api/v1/loans",
    jsonBody(
      { book_id: input.bookId, borrower_name: input.borrowerName },
      newIdempotencyKey(),
    ),
  );
}

export function returnLoan(loanId: string): Promise<LoanRecord> {
  return request<LoanRecord>(
    `/api/v1/loans/${encodeURIComponent(loanId)}/return`,
    { method: "POST", headers: { "Idempotency-Key": newIdempotencyKey() } },
  );
}

export function borrowUncodedBook(input: {
  isbn: string;
  borrowerName: string;
}): Promise<LoanRecord> {
  return request<LoanRecord>(
    "/api/v1/loans/uncoded",
    jsonBody(
      { isbn: input.isbn, borrower_name: input.borrowerName },
      newIdempotencyKey(),
    ),
  );
}

export function returnUncodedBook(input: {
  isbn: string;
  borrowerName: string;
}): Promise<LoanRecord> {
  return request<LoanRecord>(
    "/api/v1/loans/uncoded/return",
    jsonBody(
      { isbn: input.isbn, borrower_name: input.borrowerName },
      newIdempotencyKey(),
    ),
  );
}

export function listLoans(): Promise<{ items: LoanRecord[] }> {
  return request<{ items: LoanRecord[] }>("/api/v1/loans");
}

export function reserveBook(input: {
  bookId: string;
  holderName: string;
}): Promise<ReservationRecord> {
  return request<ReservationRecord>(
    "/api/v1/reservations",
    jsonBody(
      { book_id: input.bookId, holder_name: input.holderName },
      newIdempotencyKey(),
    ),
  );
}

export function releaseReservation(
  reservationId: string,
): Promise<ReservationRecord> {
  return request<ReservationRecord>(
    `/api/v1/reservations/${encodeURIComponent(reservationId)}/release`,
    { method: "POST", headers: { "Idempotency-Key": newIdempotencyKey() } },
  );
}

export function listReservations(): Promise<{ items: ReservationRecord[] }> {
  return request<{ items: ReservationRecord[] }>("/api/v1/reservations");
}

export function getHealth(): Promise<HealthResponse> {
  return request<HealthResponse>("/api/v1/health");
}

export function coverUrl(isbn: string): string {
  return `/api/v1/covers/${encodeURIComponent(isbn)}`;
}
