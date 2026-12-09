import { useState } from "react";
import { Alert, Button, Form, Input, Typography } from "antd";
import { ApiError, login, type User } from "@elib/api-client";
import MobileQr from "./MobileQr";

const { Title, Paragraph, Text } = Typography;

interface LoginValues {
  username: string;
  password: string;
}

interface LoginScreenProps {
  onLogin: (user: User) => void;
  notice?: string;
}

export default function LoginScreen({ onLogin, notice }: LoginScreenProps) {
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  async function handleFinish(values: LoginValues) {
    setLoading(true);
    setError(null);
    try {
      const response = await login(values.username, values.password);
      onLogin(response.user);
    } catch (reason) {
      setError(
        reason instanceof ApiError
          ? reason.message
          : "登录失败，请检查网络或后端服务",
      );
    } finally {
      setLoading(false);
    }
  }

  return (
    <div className="login-page">
      <div className="login-card">
        <div className="login-brand">
          <span className="brand-mark">EL</span>
          <div>
            <Title level={3} className="login-title">
              Einsteinium Library
            </Title>
            <Text type="secondary">系统管理员 / 图书馆员 / 图书管理员 / 读者</Text>
          </div>
        </div>

        <Paragraph className="login-lead">
          系统管理员管理账号；图书馆员负责图书采编；图书管理员负责借出、归还与保留；读者仅查询。
        </Paragraph>

        {notice && <Alert type="success" showIcon message={notice} className="stack" />}
        {error && (
          <Alert
            type="error"
            showIcon
            message="无法登录"
            description={error}
            className="stack"
          />
        )}

        <Form<LoginValues>
          layout="vertical"
          size="large"
          onFinish={handleFinish}
          requiredMark={false}
        >
          <Form.Item
            label="用户名"
            name="username"
            rules={[{ required: true, message: "请输入用户名" }]}
          >
            <Input autoComplete="username" placeholder="例如 librarian1" />
          </Form.Item>
          <Form.Item
            label="密码"
            name="password"
            rules={[{ required: true, message: "请输入密码" }]}
          >
            <Input.Password autoComplete="current-password" placeholder="密码" />
          </Form.Item>
          <Button type="primary" htmlType="submit" block loading={loading}>
            登录
          </Button>
        </Form>

        <div className="login-mobile-entry">
          <div>
            <Text strong>手机端入口</Text>
            <Paragraph type="secondary" className="login-mobile-hint">
              手机与 Mac 连同一 Wi-Fi，扫描二维码打开扫码采编/查询页。
            </Paragraph>
          </div>
          <MobileQr size={112} />
        </div>

        <Paragraph type="secondary" className="login-foot">
          首次使用请先在服务器终端运行
          <code>cargo run -p elib-server -- admin create --username admin --display-name 管理员</code>
          创建管理员。
        </Paragraph>
      </div>
    </div>
  );
}
