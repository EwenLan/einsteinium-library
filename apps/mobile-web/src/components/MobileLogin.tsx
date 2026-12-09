import { useState, type FormEvent } from "react";
import { Button, Input } from "antd-mobile";
import { ApiError, login, type User } from "@elib/api-client";

interface MobileLoginProps {
  onLogin: (user: User) => void;
}

export default function MobileLogin({ onLogin }: MobileLoginProps) {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    if (!username.trim() || !password) {
      setError("请输入用户名和密码");
      return;
    }
    setLoading(true);
    setError(null);
    try {
      const response = await login(username.trim(), password);
      onLogin(response.user);
    } catch (reason) {
      setError(
        reason instanceof ApiError
          ? reason.message
          : "登录失败，请确认服务已启动",
      );
    } finally {
      setLoading(false);
    }
  }

  return (
    <div className="login-shell">
      <div className="login-card">
        <div className="hero-mark login-mark">EL</div>
        <p className="eyebrow">Einsteinium Library</p>
        <h1>账号登录</h1>
        <p className="login-sub">图书馆员可扫码采编；图书管理员/读者可扫码查询馆藏状态。</p>

        {error && (
          <div className="flash flash-error" role="alert">
            {error}
          </div>
        )}

        <form onSubmit={(event) => void handleSubmit(event)} className="login-form">
          <label className="field-label" htmlFor="mobile-username">
            用户名
          </label>
          <Input
            id="mobile-username"
            value={username}
            onChange={setUsername}
            placeholder="librarian1"
            autoComplete="username"
          />
          <label className="field-label" htmlFor="mobile-password">
            密码
          </label>
          <Input
            id="mobile-password"
            value={password}
            onChange={setPassword}
            type="password"
            placeholder="密码"
            autoComplete="current-password"
          />
          <Button
            block
            type="submit"
            color="primary"
            size="large"
            loading={loading}
          >
            登录
          </Button>
        </form>

        <p className="login-foot">
          账号由系统管理员在桌面端创建。忘记密码请联系系统管理员重置。
        </p>
      </div>
    </div>
  );
}
