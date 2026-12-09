import { useEffect, useState } from "react";
import { Button, Layout, Modal, Space, Spin, Tabs, Tag, Typography } from "antd";
import {
  ApiError,
  ROLE_LABELS,
  canAcquire,
  canManageLoans,
  canManageUsers,
  canQuery,
  getMe,
  logout,
  type User,
} from "@elib/api-client";

import AdminDashboard from "./components/AdminDashboard";
import CatalogPanel from "./components/CatalogPanel";
import ChangePasswordModal from "./components/ChangePasswordModal";
import LoginScreen from "./components/LoginScreen";
import MobileQr from "./components/MobileQr";

const { Header, Content, Footer } = Layout;
const { Title, Text } = Typography;

export default function App() {
  const [user, setUser] = useState<User | null>(null);
  const [loading, setLoading] = useState(true);
  const [loginNotice, setLoginNotice] = useState<string | undefined>();
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [qrOpen, setQrOpen] = useState(false);

  useEffect(() => {
    let cancelled = false;
    getMe()
      .then((response) => {
        if (!cancelled) {
          setUser(response.user);
        }
      })
      .catch((reason: unknown) => {
        if (!cancelled && !(reason instanceof ApiError && reason.status === 401)) {
          setLoginNotice("无法连接后端，请确认服务已启动");
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function handleLogout() {
    try {
      await logout();
    } catch {
      // 会话可能已过期；仍然回到登录页。
    }
    setUser(null);
    setLoginNotice("已退出登录");
  }

  if (loading) {
    return (
      <div className="center-screen">
        <Spin size="large" />
      </div>
    );
  }

  if (!user) {
    return (
      <LoginScreen
        notice={loginNotice}
        onLogin={(nextUser) => {
          setUser(nextUser);
          setLoginNotice(undefined);
        }}
      />
    );
  }

  return (
    <Layout className="page">
      <Header className="header">
        <div className="brand">
          <span className="brand-mark">EL</span>
          <div>
            <Title level={4} className="brand-title">
              Einsteinium Library
            </Title>
            <Text className="brand-sub">扫码 · 借阅 · 管理</Text>
          </div>
        </div>
        <div className="header-user">
          <Space size={4} wrap>
            {user.tags.map((tag) => (
              <Tag
                key={tag}
                color={
                  tag === "admin"
                    ? "gold"
                    : tag === "librarian"
                      ? "green"
                      : tag === "book_manager"
                        ? "blue"
                        : "default"
                }
              >
                {ROLE_LABELS[tag]}
              </Tag>
            ))}
          </Space>
          <Text className="header-name">{user.display_name}</Text>
          <Button size="small" onClick={() => setQrOpen(true)}>
            手机端
          </Button>
          <Button size="small" onClick={() => setPasswordOpen(true)}>
            修改密码
          </Button>
          <Button size="small" onClick={() => void handleLogout()}>
            退出
          </Button>
        </div>
      </Header>

      <Content className="content">
        {canManageUsers(user.tags) ? (
          <Tabs
            className="role-tabs"
            defaultActiveKey="users"
            items={[
              {
                key: "users",
                label: "账号管理",
                children: <AdminDashboard currentUser={user} />,
              },
              ...(canQuery(user.tags)
                ? [
                    {
                      key: "catalog",
                      label: "书目与流通",
                      children: <CatalogPanel tags={user.tags} />,
                    },
                  ]
                : []),
            ]}
          />
        ) : canQuery(user.tags) ? (
          <CatalogPanel tags={user.tags} />
        ) : (
          <div className="panel-empty">
            当前账号只有账号管理标签，没有书目查询权限。请联系系统管理员添加读者/图书馆员/图书管理员标签。
          </div>
        )}
      </Content>

      <Footer className="footer">
        当前登录：{user.username} ·{" "}
        {canAcquire(user.tags)
          ? "可进行图书采编"
          : canManageLoans(user.tags)
            ? "可管理借阅与保留"
            : canQuery(user.tags)
              ? "仅查询书目"
              : "仅账号管理"}
      </Footer>

      <Modal
        title="手机端入口"
        open={qrOpen}
        onCancel={() => setQrOpen(false)}
        footer={null}
        width={360}
      >
        <div className="qr-modal">
          <MobileQr size={220} />
          <Text type="secondary">
            手机与 Mac 连同一 Wi-Fi，扫码打开扫码采编/查询页。
          </Text>
        </div>
      </Modal>

      <ChangePasswordModal
        open={passwordOpen}
        onClose={() => setPasswordOpen(false)}
        onChanged={() => {
          setUser(null);
          setLoginNotice("密码已修改，请使用新密码重新登录");
        }}
      />
    </Layout>
  );
}
