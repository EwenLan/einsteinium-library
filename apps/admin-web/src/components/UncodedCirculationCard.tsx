import { useState } from "react";
import { Button, Card, Input, Modal, Space, Typography } from "antd";
import { IsbnError, normalizeIsbn } from "@elib/shared";
import {
  ApiError,
  borrowUncodedBook,
  listBooks,
  returnUncodedBook,
} from "@elib/api-client";

const { Text, Paragraph } = Typography;

interface UncodedCirculationCardProps {
  onChanged: () => void;
}

type Action = "borrow" | "return";

export default function UncodedCirculationCard({
  onChanged,
}: UncodedCirculationCardProps) {
  const [isbn, setIsbn] = useState("");
  const [borrowerName, setBorrowerName] = useState("");
  const [busy, setBusy] = useState<Action | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function prepare(action: Action) {
    if (busy) {
      return;
    }
    setError(null);
    let isbn13: string;
    try {
      isbn13 = normalizeIsbn(isbn);
    } catch (reason) {
      setError(reason instanceof IsbnError ? reason.message : "无法识别 ISBN");
      return;
    }
    const name = borrowerName.trim();
    if (!name) {
      setError("请输入读者姓名");
      return;
    }
    setBusy(action);
    try {
      const matches = await listBooks(isbn13, 20);
      const book = matches.items.find((item) => item.isbn13 === isbn13);
      if (!book) {
        setError("馆藏中没有这个 ISBN，请先确认书目是否已入藏");
        setBusy(null);
        return;
      }
      if (action === "borrow" && book.available_copies <= 0) {
        setError("该题名当前没有可借馆藏");
        setBusy(null);
        return;
      }
      Modal.confirm({
        title:
          action === "borrow"
            ? "确认借阅无馆藏编码图书"
            : "确认归还无馆藏编码图书",
        content:
          action === "borrow"
            ? `将为 ${name} 从《${book.title}》借阅一册无馆藏编码的馆藏。同一读者不能同时持有同一题名的多本无编码书。`
            : `将从 ${name} 名下归还《${book.title}》的一册馆藏；若有多册在借，只归还应还日期最早的一册，不会一次归还多册。`,
        okText: action === "borrow" ? "确认借阅" : "确认归还",
        cancelText: "取消",
        onOk: async () => {
          try {
            if (action === "borrow") {
              await borrowUncodedBook({ isbn: isbn13, borrowerName: name });
            } else {
              await returnUncodedBook({ isbn: isbn13, borrowerName: name });
            }
            setIsbn("");
            setBorrowerName("");
            onChanged();
          } catch (reason) {
            setError(reason instanceof ApiError ? reason.message : "操作失败");
          } finally {
            setBusy(null);
          }
        },
        onCancel: () => setBusy(null),
      });
    } catch (reason) {
      setBusy(null);
      setError(reason instanceof ApiError ? reason.message : "查询书目失败");
    }
  }

  return (
    <Card className="acquisition-card" size="small">
      <Space direction="vertical" style={{ width: "100%" }} size="small">
        <div>
          <Text strong>无编码借阅 / 归还</Text>
          <Paragraph type="secondary" style={{ marginBottom: 8 }}>
            扫描或输入 ISBN 和读者姓名；确认后只选择一册馆藏。无编码借阅要求同一读者同一题名只能持有一册。
          </Paragraph>
        </div>
        <Space wrap>
          <Input
            value={isbn}
            onChange={(event) => setIsbn(event.target.value)}
            placeholder="扫描或输入 ISBN"
            inputMode="numeric"
            maxLength={20}
            style={{ width: 240 }}
            aria-label="流通 ISBN"
          />
          <Input
            value={borrowerName}
            onChange={(event) => setBorrowerName(event.target.value)}
            placeholder="读者姓名"
            maxLength={64}
            style={{ width: 180 }}
            aria-label="流通读者姓名"
          />
          <Button
            type="primary"
            loading={busy === "borrow"}
            disabled={busy !== null}
            onClick={() => void prepare("borrow")}
          >
            借阅无编码
          </Button>
          <Button
            loading={busy === "return"}
            disabled={busy !== null}
            onClick={() => void prepare("return")}
          >
            归还无编码
          </Button>
        </Space>
        {error && <Text type="danger">{error}</Text>}
      </Space>
    </Card>
  );
}
