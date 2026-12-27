import { useState } from "react";
import { Button, Dialog, Input, Tag } from "antd-mobile";
import type {
  BookListItem,
  BookLookup,
  CreateBookResponse,
} from "@elib/api-client";

interface BookCardProps {
  book: BookLookup;
  saving: boolean;
  copyLoading: boolean;
  actionLoading: boolean;
  saved: CreateBookResponse | null;
  holding: BookListItem | null;
  canAcquire: boolean;
  canManageLoans: boolean;
  onSave: () => void;
  onAdjustCopy: (delta: 1 | -1) => void;
  onBorrow: (borrowerName: string) => void;
  onReturnUncoded: (borrowerName: string) => void;
  onReturn: (loanId: string) => void;
  onReserve: (holderName: string) => void;
  onRelease: (reservationId: string) => void;
  onScanAgain: () => void;
}

const SOURCE_LABELS: Record<string, string> = {
  douban: "豆瓣",
  google_books: "Google Books",
  open_library: "Open Library",
};

function displaySource(source: string): string {
  return SOURCE_LABELS[source] ?? source;
}

function formatDate(value: string | null): string {
  if (!value) {
    return "—";
  }
  return new Date(value).toLocaleDateString("zh-CN");
}

export default function BookCard({
  book,
  saving,
  copyLoading,
  actionLoading,
  saved,
  holding,
  canAcquire,
  canManageLoans,
  onSave,
  onAdjustCopy,
  onBorrow,
  onReturnUncoded,
  onReturn,
  onReserve,
  onRelease,
  onScanAgain,
}: BookCardProps) {
  const [coverFailed, setCoverFailed] = useState(false);
  const [actionMode, setActionMode] = useState<
    "borrow" | "reserve" | "return_uncoded" | null
  >(null);
  const [personName, setPersonName] = useState("");
  const [copyAction, setCopyAction] = useState<1 | -1 | null>(null);

  const authors = book.authors.length > 0 ? book.authors.join(" / ") : "作者未知";
  const meta = [
    book.publisher,
    book.published_year ? `${book.published_year} 年` : null,
    book.pages ? `${book.pages} 页` : null,
    book.price,
  ].filter((item): item is string => Boolean(item));

  const holdings = saved?.book ?? holding;
  const alreadyExists = Boolean(saved ? !saved.created : holding);
  const addedCopy = Boolean(saved?.added_copy);
  const showCopyActions = Boolean(holdings && canAcquire);
  const canRemoveCopy = Boolean(
    holdings &&
      holdings.available_copies > 0 &&
      holdings.total_copies > 1,
  );
  const activeLoans = holding?.active_loans ?? [];
  const activeReservations = holding?.active_reservations ?? [];

  async function submitPerson() {
    const name = personName.trim();
    if (!name || !actionMode) {
      return;
    }
    const mode = actionMode;
    if (mode === "borrow" || mode === "return_uncoded") {
      const borrowing = mode === "borrow";
      const confirmed = await Dialog.confirm({
        title: borrowing
          ? "确认借阅无馆藏编码图书"
          : "确认归还无馆藏编码图书",
        content: borrowing
          ? "将借阅一册无馆藏编码的馆藏；同一读者不能同时持有同一题名的多本无编码书。"
          : "将归还该读者名下这一题名的一册馆藏；有多册在借时只归还到期日最早的一册。",
        confirmText: borrowing ? "借阅" : "归还",
        cancelText: "取消",
      });
      if (!confirmed) {
        return;
      }
      if (borrowing) {
        onBorrow(name);
      } else {
        onReturnUncoded(name);
      }
    } else {
      onReserve(name);
    }
    setActionMode(null);
    setPersonName("");
  }

  return (
    <section className="panel book-panel" aria-live="polite">
      <div className="panel-title">
        <h2>识别结果</h2>
        <div className="tag-row">
          <Tag color="primary" fill="outline">
            {displaySource(book.source)}
          </Tag>
          {book.cached && (
            <Tag color="warning" fill="outline">
              {book.stale ? "旧缓存" : "缓存"}
            </Tag>
          )}
        </div>
      </div>

      <div className="book-main">
        <div className="cover-frame">
          {book.cover_url && !coverFailed ? (
            <img
              src={book.cover_url}
              alt={`${book.title} 封面`}
              loading="lazy"
              onError={() => setCoverFailed(true)}
            />
          ) : (
            <div className="cover-placeholder" aria-hidden="true">
              <span>{book.title.slice(0, 1) || "书"}</span>
            </div>
          )}
        </div>

        <div className="book-info">
          <h3>{book.title}</h3>
          {book.subtitle && <p className="subtitle">{book.subtitle}</p>}
          <p className="authors">{authors}</p>
          <p className="meta">{meta.join(" · ") || "出版信息待补全"}</p>
          <p className="isbn">ISBN {book.isbn13}</p>
        </div>
      </div>

      {book.summary && (
        <details className="summary">
          <summary>内容简介</summary>
          <p>{book.summary}</p>
        </details>
      )}

      {holdings && (
        <div className="holdings-panel" aria-label="馆藏数量">
          <div className="holdings-grid">
            <div>
              <strong>{holdings.total_copies}</strong>
              <span>馆藏</span>
            </div>
            <div>
              <strong>{holdings.available_copies}</strong>
              <span>可借</span>
            </div>
            <div>
              <strong>{holdings.borrowed_copies}</strong>
              <span>借出</span>
            </div>
            <div>
              <strong>{holdings.reserved_copies}</strong>
              <span>保留</span>
            </div>
          </div>

          {alreadyExists && (
            <div className="holdings-note">
              {addedCopy ? "已增加一册馆藏" : "馆藏中已有此书"}
            </div>
          )}
        </div>
      )}

      {saved?.created && (
        <div className="saved-banner" role="status">
          <span className="saved-mark">✓</span>
          <div>
            <strong>已录入馆藏</strong>
            <p>
              {saved.book.title} · 当前馆藏 {saved.book.total_copies} 册
            </p>
          </div>
        </div>
      )}

      {showCopyActions && copyAction === null && (
        <div className="copy-actions">
          <Button
            color="primary"
            size="middle"
            onClick={() => setCopyAction(1)}
          >
            馆藏 +1
          </Button>
          <Button size="middle" onClick={() => setCopyAction(-1)}>
            馆藏 -1
          </Button>
        </div>
      )}

      {showCopyActions && copyAction !== null && (
        <div className="copy-confirm">
          <div>
            <strong>
              确认{copyAction === 1 ? "增加" : "减少"}一册馆藏？
            </strong>
            <p>
              当前馆藏 {holdings?.total_copies} 册，可借{" "}
              {holdings?.available_copies} 册；操作后馆藏{" "}
              {(holdings?.total_copies ?? 0) + copyAction} 册。
            </p>
            {copyAction === -1 && !canRemoveCopy && (
              <p className="copy-warning">
                {holdings && holdings.available_copies <= 0
                  ? "当前可借为 0，借出/保留中的册数不能减少。"
                  : "至少保留 1 册；如需移除全部请下架书目。"}
              </p>
            )}
          </div>
          <div className="copy-confirm-actions">
            <Button
              size="small"
              color="primary"
              loading={copyLoading}
              disabled={copyAction === -1 && !canRemoveCopy}
              onClick={() => {
                const delta = copyAction;
                setCopyAction(null);
                onAdjustCopy(delta);
              }}
            >
              确认{copyAction === 1 ? "增加" : "减少"}
            </Button>
            <Button
              size="small"
              fill="none"
              onClick={() => setCopyAction(null)}
            >
              取消
            </Button>
          </div>
        </div>
      )}

      {alreadyExists && addedCopy && (
        <div className="saved-banner saved-banner-copy" role="status">
          <span className="saved-mark">+1</span>
          <div>
            <strong>馆藏数量已增加</strong>
            <p>当前馆藏 {holdings?.total_copies} 册</p>
          </div>
        </div>
      )}

      {!saved && !holding && canAcquire && (
        <Button
          block
          color="primary"
          size="large"
          loading={saving}
          onClick={onSave}
        >
          录入馆藏
        </Button>
      )}

      {canManageLoans && holding && (
        <div className="circ-panel">
          <div className="circ-head">
            <strong>流通操作</strong>
            <span>借出 / 归还 / 保留</span>
          </div>

          <div className="circ-buttons">
            <Button
              color="primary"
              size="middle"
              disabled={holding.available_copies <= 0}
              onClick={() => {
                setActionMode("borrow");
                setPersonName("");
              }}
            >
              借出
            </Button>
            <Button
              size="middle"
              disabled={holding.available_copies <= 0}
              onClick={() => {
                setActionMode("reserve");
                setPersonName("");
              }}
            >
              保留
            </Button>
            <Button
              size="middle"
              disabled={activeLoans.length === 0}
              onClick={() => {
                setActionMode("return_uncoded");
                setPersonName("");
              }}
            >
              归还无编码
            </Button>
          </div>

          {actionMode && (
            <form
              className="circ-form"
              onSubmit={(event) => {
                event.preventDefault();
                void submitPerson();
              }}
            >
              <Input
                value={personName}
                onChange={setPersonName}
                placeholder={
                  actionMode === "reserve" ? "保留人姓名" : "读者姓名"
                }
                aria-label={
                  actionMode === "reserve" ? "保留人姓名" : "读者姓名"
                }
              />
              <Button
                type="submit"
                color="primary"
                size="small"
                loading={actionLoading}
                disabled={!personName.trim()}
              >
                确认
              </Button>
              <Button
                size="small"
                fill="none"
                onClick={() => {
                  setActionMode(null);
                  setPersonName("");
                }}
              >
                取消
              </Button>
            </form>
          )}

          {activeLoans.length > 0 && (
            <div className="circ-list">
              <div className="circ-list-title">当前借出</div>
              {activeLoans.map((loan) => (
                <div key={loan.id} className="circ-row">
                  <div>
                    <strong>{loan.borrower_name}</strong>
                    <span>应还 {formatDate(loan.due_at)}</span>
                  </div>
                  <Button
                    size="small"
                    loading={actionLoading}
                    onClick={() => onReturn(loan.id)}
                  >
                    归还
                  </Button>
                </div>
              ))}
            </div>
          )}

          {activeReservations.length > 0 && (
            <div className="circ-list">
              <div className="circ-list-title">当前保留</div>
              {activeReservations.map((reservation) => (
                <div key={reservation.id} className="circ-row">
                  <div>
                    <strong>{reservation.holder_name}</strong>
                    <span>保留于 {formatDate(reservation.reserved_at)}</span>
                  </div>
                  <Button
                    size="small"
                    loading={actionLoading}
                    onClick={() => onRelease(reservation.id)}
                  >
                    释放
                  </Button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {!canAcquire && !canManageLoans && !holding && (
        <p className="hint query-only-hint">
          该书目尚未入藏；当前角色仅可查询，不能采编。
        </p>
      )}

      {!canAcquire && !canManageLoans && holding && (
        <p className="hint query-only-hint">
          当前角色仅可查询书目与馆藏状态，不能修改馆藏。
        </p>
      )}

      {canManageLoans && !holding && (
        <p className="hint query-only-hint">
          该书目尚未入藏，暂时不能借出/保留；请联系图书馆员采编。
        </p>
      )}

      <Button block fill="outline" size="large" onClick={onScanAgain}>
        再扫一本
      </Button>
    </section>
  );
}
