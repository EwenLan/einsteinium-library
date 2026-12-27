import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Input, SpinLoading } from "antd-mobile";
import {
  ApiError,
  ROLE_LABELS,
  addBookCopy,
  borrowUncodedBook,
  canAcquire as roleCanAcquire,
  canManageLoans as roleCanManageLoans,
  canQuery as roleCanQuery,
  createBookFromIsbn,
  getMe,
  listBooks,
  logout,
  lookupIsbn,
  releaseReservation,
  removeBookCopy,
  reserveBook,
  returnLoan,
  returnUncodedBook,
  type BookListItem,
  type BookLookup,
  type CreateBookResponse,
  type User,
} from "@elib/api-client";
import { IsbnError, normalizeIsbn } from "@elib/shared";

import BookCard from "./components/BookCard";
import MobileLogin from "./components/MobileLogin";
import Scanner from "./components/Scanner";

const FLASH_TIMEOUT_MS = 3500;
const LOOKUP_LIMIT = 5;
const HTTP_UNAUTHORIZED = 401;

const SAMPLE_ISBNS = [
  { isbn: "9780132350884", label: "Clean Code" },
  { isbn: "9787115428028", label: "Python 编程" },
  { isbn: "9787544270878", label: "解忧杂货店" },
];

type FlashKind = "success" | "error";

interface FlashMessage {
  kind: FlashKind;
  text: string;
}

function describeError(error: unknown): string {
  if (error instanceof ApiError) {
    return error.message;
  }
  if (error instanceof Error) {
    return error.message;
  }
  return "发生了未知错误，请稍后重试";
}

export default function App() {
  const [user, setUser] = useState<User | null>(null);
  const [authLoading, setAuthLoading] = useState(true);
  const [view, setView] = useState<"home" | "scanner">("home");
  const [manual, setManual] = useState("");
  const [flash, setFlash] = useState<FlashMessage | null>(null);
  const flashTimer = useRef<number | null>(null);
  const [lastRaw, setLastRaw] = useState("");
  const [book, setBook] = useState<BookLookup | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [saving, setSaving] = useState(false);
  const [copyLoading, setCopyLoading] = useState(false);
  const [actionLoading, setActionLoading] = useState(false);
  const [holding, setHolding] = useState<BookListItem | null>(null);
  const [saved, setSaved] = useState<CreateBookResponse | null>(null);

  const secureContext = window.isSecureContext;
  const canAcquire = user ? roleCanAcquire(user.tags) : false;
  const canManageLoans = user ? roleCanManageLoans(user.tags) : false;
  const canQuery = user ? roleCanQuery(user.tags) : false;

  useEffect(() => {
    let cancelled = false;
    getMe()
      .then((response) => {
        if (!cancelled) {
          setUser(response.user);
        }
      })
      .catch((reason: unknown) => {
        if (!cancelled && !(reason instanceof ApiError && reason.status === HTTP_UNAUTHORIZED)) {
          setFlash({
            kind: "error",
            text: "无法连接后端，请确认服务已启动",
          });
        }
      })
      .finally(() => {
        if (!cancelled) {
          setAuthLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const notify = useCallback((text: string, kind: FlashKind = "error") => {
    setFlash({ kind, text });
    if (flashTimer.current !== null) {
      window.clearTimeout(flashTimer.current);
    }
    flashTimer.current = window.setTimeout(() => {
      setFlash(null);
      flashTimer.current = null;
    }, FLASH_TIMEOUT_MS);
  }, []);

  useEffect(() => {
    return () => {
      if (flashTimer.current !== null) {
        window.clearTimeout(flashTimer.current);
      }
    };
  }, []);

  const refreshHolding = useCallback(async (isbn13: string) => {
    try {
      const matches = await listBooks(isbn13, LOOKUP_LIMIT);
      setHolding(
        matches.items.find((item) => item.isbn13 === isbn13) ?? null,
      );
    } catch {
      // 查询失败时保留上一次计数；下一次操作会重新校验。
    }
  }, []);

  const handleIsbn = useCallback(async (raw: string, mode: "scan" | "manual" = "manual") => {
    const trimmed = raw.trim();
    if (!trimmed) {
      return;
    }

    let isbn: string;
    try {
      isbn = normalizeIsbn(trimmed);
    } catch (normalizeError) {
      const message =
        normalizeError instanceof IsbnError
          ? normalizeError.message
          : "无法识别 ISBN";
      // 非 ISBN 条码也必须退出黑屏取景页，否则提示会留在另一个页面。
      setView("home");
      setBusy(false);
      notify(message, "error");
      return;
    }

    setLastRaw(isbn);
    setView("home");
    setBusy(true);
    setError(null);
    setBook(null);
    setSaved(null);
    setHolding(null);

    try {
      const [result, matches] = await Promise.all([
        lookupIsbn(isbn),
        listBooks(isbn, LOOKUP_LIMIT).catch(() => null),
      ]);
      setBook(result);
      setHolding(
        matches?.items.find((item) => item.isbn13 === result.isbn13) ?? null,
      );
      setBusy(false);

      // 扫码的意图就是录入：识别成功后直接写入书目；
      // 手工输入保留“确认后再录入”，避免误录。
      if (mode === "scan" && canAcquire) {
        setSaving(true);
        try {
          const savedResult = await createBookFromIsbn(result.isbn13);
          setSaved(savedResult);
          await refreshHolding(savedResult.book.isbn13);
          notify(
            savedResult.created
              ? "扫码已录入馆藏"
              : "馆藏中已有此书，请在下方确认是否增加一册",
            savedResult.created ? "success" : "error",
          );
        } catch (saveError) {
          if (saveError instanceof ApiError && saveError.status === 401) {
            setUser(null);
            notify("会话已过期，请重新登录", "error");
          } else {
            notify(`书目查询成功，但录入失败：${describeError(saveError)}`, "error");
          }
        } finally {
          setSaving(false);
        }
      }
    } catch (lookupError) {
      setError(describeError(lookupError));
    } finally {
      setBusy(false);
    }
  }, [canAcquire, notify]);

  async function handleSave() {
    if (!book || saving) {
      return;
    }
    setSaving(true);
    try {
      const result = await createBookFromIsbn(book.isbn13);
      setSaved(result);
      await refreshHolding(result.book.isbn13);
      notify(
        result.created
          ? "已录入馆藏"
          : "馆藏中已有此书，请确认是否增加一册",
        result.created ? "success" : "error",
      );
    } catch (saveError) {
      if (saveError instanceof ApiError && saveError.status === 401) {
        setUser(null);
        notify("会话已过期，请重新登录", "error");
      } else {
        notify(describeError(saveError), "error");
      }
    } finally {
      setSaving(false);
    }
  }

  async function handleAdjustCopy(delta: 1 | -1) {
    const target = saved?.book ?? holding;
    if (!target || copyLoading) {
      return;
    }
    setCopyLoading(true);
    try {
      const updated =
        delta === 1
          ? await addBookCopy(target.id)
          : await removeBookCopy(target.id);
      setSaved({
        created: false,
        added_copy: delta === 1,
        book: updated,
      });
      await refreshHolding(updated.isbn13);
      notify(
        `馆藏${delta === 1 ? "增加" : "减少"}到 ${updated.total_copies} 册`,
        "success",
      );
    } catch (copyError) {
      if (copyError instanceof ApiError && copyError.status === 401) {
        setUser(null);
        notify("会话已过期，请重新登录", "error");
      } else {
        notify(describeError(copyError), "error");
      }
    } finally {
      setCopyLoading(false);
    }
  }

  async function handleBorrow(borrowerName: string) {
    if (!holding || actionLoading) {
      return;
    }
    setActionLoading(true);
    try {
      await borrowUncodedBook({
        isbn: holding.isbn13,
        borrowerName,
      });
      notify(`《${holding.title}》已借给 ${borrowerName}`, "success");
      await refreshHolding(holding.isbn13);
    } catch (borrowError) {
      if (borrowError instanceof ApiError && borrowError.status === 401) {
        setUser(null);
        notify("会话已过期，请重新登录", "error");
      } else {
        notify(describeError(borrowError), "error");
      }
    } finally {
      setActionLoading(false);
    }
  }

  async function handleReturnUncoded(borrowerName: string) {
    if (!holding || actionLoading) {
      return;
    }
    setActionLoading(true);
    try {
      await returnUncodedBook({
        isbn: holding.isbn13,
        borrowerName,
      });
      notify(`《${holding.title}》已归还一册无编码馆藏`, "success");
      await refreshHolding(holding.isbn13);
    } catch (returnError) {
      if (returnError instanceof ApiError && returnError.status === 401) {
        setUser(null);
        notify("会话已过期，请重新登录", "error");
      } else {
        notify(describeError(returnError), "error");
      }
    } finally {
      setActionLoading(false);
    }
  }

  async function handleReturn(loanId: string) {
    if (!holding || actionLoading) {
      return;
    }
    setActionLoading(true);
    try {
      await returnLoan(loanId);
      notify(`《${holding.title}》已归还`, "success");
      await refreshHolding(holding.isbn13);
    } catch (returnError) {
      notify(describeError(returnError), "error");
    } finally {
      setActionLoading(false);
    }
  }

  async function handleReserve(holderName: string) {
    if (!holding || actionLoading) {
      return;
    }
    setActionLoading(true);
    try {
      await reserveBook({
        bookId: holding.id,
        holderName,
      });
      notify(`《${holding.title}》已保留给 ${holderName}`, "success");
      await refreshHolding(holding.isbn13);
    } catch (reserveError) {
      notify(describeError(reserveError), "error");
    } finally {
      setActionLoading(false);
    }
  }

  async function handleRelease(reservationId: string) {
    if (!holding || actionLoading) {
      return;
    }
    setActionLoading(true);
    try {
      await releaseReservation(reservationId);
      notify(`《${holding.title}》的保留已释放`, "success");
      await refreshHolding(holding.isbn13);
    } catch (releaseError) {
      notify(describeError(releaseError), "error");
    } finally {
      setActionLoading(false);
    }
  }

  async function handleLogout() {
    try {
      await logout();
    } catch {
      // 会话可能已过期。
    }
    setUser(null);
    setBook(null);
    setSaved(null);
    setHolding(null);
    setView("home");
    setManual("");
  }

  if (authLoading) {
    return (
      <div className="center-screen">
        <SpinLoading color="primary" />
      </div>
    );
  }

  if (!user) {
    return <MobileLogin onLogin={setUser} />;
  }

  if (!canQuery) {
    return (
      <div className="login-shell">
        <div className="login-card">
          <div className="hero-mark login-mark">EL</div>
          <p className="eyebrow">Einsteinium Library</p>
          <h1>仅账号管理权限</h1>
          <p className="login-sub">
            当前账号没有读者/图书馆员/图书管理员标签，不能查询或采编图书。
            请使用桌面端管理账号，或让系统管理员添加相应标签。
          </p>
          <button
            type="button"
            className="link-button"
            onClick={() => void handleLogout()}
          >
            退出登录
          </button>
        </div>
      </div>
    );
  }

  if (view === "scanner") {
    return (
      <Scanner
        onDetected={(text) => {
          void handleIsbn(text, "scan");
        }}
        onClose={() => setView("home")}
        onNotify={notify}
      />
    );
  }

  return (
    <div className="app-shell">
      <header className="hero">
        <div className="hero-mark">EL</div>
        <div>
          <p className="eyebrow">Einsteinium Library · Mobile</p>
          <h1>{canAcquire ? "扫码采编" : "扫码查询"}</h1>
          <p className="hero-sub">
            {canAcquire
              ? "扫描书背 ISBN，查询书目并录入/增加馆藏。"
              : "扫描书背 ISBN，查询书目与馆藏状态。"}
          </p>
        </div>
      </header>

      <div className="user-strip">
        <span>
          {user.tags.map((tag) => ROLE_LABELS[tag]).join(" + ")} ·{" "}
          {user.display_name}
        </span>
        <button type="button" className="link-button" onClick={() => void handleLogout()}>
          退出
        </button>
      </div>

      {flash && (
        <div className={`flash flash-${flash.kind}`} role="status">
          {flash.text}
        </div>
      )}

      {!secureContext && (
        <div className="banner banner-warn">
          当前通过 HTTP 访问，浏览器不会开放实时摄像头。可以继续使用
          <strong>拍照识别</strong>或手工输入；要体验实时扫码，请按管理员提供的
          <code>/setup</code> 页面安装证书后改用 HTTPS。
        </div>
      )}

      <section className="panel scan-panel">
        <div className="scan-visual" aria-hidden="true">
          <span className="scan-corner tl" />
          <span className="scan-corner tr" />
          <span className="scan-corner bl" />
          <span className="scan-corner br" />
          <span className="scan-line" />
          <span className="scan-glyph">|||| ||| ||||| || ||||</span>
        </div>
        <Button
          block
          color="primary"
          size="large"
          className="scan-button"
          onClick={() => setView("scanner")}
        >
          打开摄像头扫描
        </Button>
        <p className="hint">
          {canAcquire
            ? "扫码成功后自动录入；重复 ISBN 会先显示馆藏数量并询问是否增加一册。"
            : "当前角色仅可查询书目与馆藏状态。"}
        </p>
      </section>

      {busy && (
        <section className="panel state-panel" aria-live="polite">
          <SpinLoading color="primary" />
          <div>
            <strong>正在查询书目…</strong>
            <p className="muted">首次查询会请求外部书目源，之后走本地缓存。</p>
          </div>
        </section>
      )}

      {error && !busy && (
        <section className="panel state-panel state-error" role="alert">
          <div className="state-icon">!</div>
          <div>
            <strong>没有拿到书目信息</strong>
            <p className="muted">{error}</p>
            <div className="row gap">
              <Button
                size="small"
                color="primary"
                fill="outline"
                onClick={() => {
                  if (lastRaw) {
                    void handleIsbn(lastRaw);
                  }
                }}
              >
                重试
              </Button>
              <Button
                size="small"
                fill="none"
                onClick={() => {
                  setError(null);
                  setManual(lastRaw);
                }}
              >
                检查 ISBN
              </Button>
            </div>
          </div>
        </section>
      )}

      {book && !busy && (
        <BookCard
          book={book}
          saving={saving}
          copyLoading={copyLoading}
          saved={saved}
          holding={holding}
          canAcquire={canAcquire}
          canManageLoans={canManageLoans}
          actionLoading={actionLoading}
          onSave={() => {
            void handleSave();
          }}
          onAdjustCopy={(delta) => {
            void handleAdjustCopy(delta);
          }}
          onBorrow={(name) => {
            void handleBorrow(name);
          }}
          onReturnUncoded={(name) => {
            void handleReturnUncoded(name);
          }}
          onReturn={(loanId) => {
            void handleReturn(loanId);
          }}
          onReserve={(name) => {
            void handleReserve(name);
          }}
          onRelease={(reservationId) => {
            void handleRelease(reservationId);
          }}
          onScanAgain={() => {
            setBook(null);
            setError(null);
            setSaved(null);
            setHolding(null);
            setView("scanner");
          }}
        />
      )}

      <section className="panel">
        <div className="panel-title">
          <h2>手工输入</h2>
          <span className="muted">ISBN-10 / ISBN-13 均可</span>
        </div>
        <form
          className="manual-form"
          onSubmit={(event) => {
            event.preventDefault();
            void handleIsbn(manual);
          }}
        >
          <Input
            value={manual}
            onChange={setManual}
            placeholder="978-7-115-42802-8"
            clearable
            inputMode="numeric"
            maxLength={20}
            aria-label="ISBN"
          />
          <Button type="submit" color="primary" loading={busy}>
            查询
          </Button>
        </form>

        <div className="sample-row">
          <span className="muted">没有实体书？试试：</span>
          {SAMPLE_ISBNS.map((item) => (
            <button
              key={item.isbn}
              type="button"
              className="chip"
              onClick={() => {
                setManual(item.isbn);
                void handleIsbn(item.isbn);
              }}
            >
              {item.label}
            </button>
          ))}
        </div>
      </section>

      <footer className="footer">
        <p>
          数据源：豆瓣移动端书目接口作为最后回退；生产环境应替换为有授权的书目源。
        </p>
      </footer>
    </div>
  );
}
