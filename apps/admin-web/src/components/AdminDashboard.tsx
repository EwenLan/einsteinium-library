import { useCallback, useEffect, useState } from "react";
import {
  Alert,
  Button,
  Card,
  Form,
  Input,
  Modal,
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
  Typography,
  type TableColumnsType,
} from "antd";
import {
  ApiError,
  ROLE_LABELS,
  createUser,
  deleteUser,
  listUsers,
  updateUser,
  type User,
  type UserRole,
} from "@elib/api-client";

const { Title, Paragraph, Text } = Typography;

interface CreateValues {
  username: string;
  display_name: string;
  password: string;
  confirm_password: string;
  tags: UserRole[];
}

interface EditValues {
  display_name: string;
  tags: UserRole[];
}

interface ResetValues {
  password: string;
  confirm_password: string;
}

function formatTime(value: string | null): string {
  if (!value) {
    return "从未登录";
  }
  return new Date(value).toLocaleString("zh-CN", { hour12: false });
}

interface AdminDashboardProps {
  currentUser: User;
}

const ROLE_COLORS: Record<UserRole, string> = {
  admin: "gold",
  librarian: "green",
  book_manager: "blue",
  reader: "default",
};

export default function AdminDashboard({ currentUser }: AdminDashboardProps) {
  const [users, setUsers] = useState<User[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [createLoading, setCreateLoading] = useState(false);
  const [editing, setEditing] = useState<User | null>(null);
  const [editLoading, setEditLoading] = useState(false);
  const [resetting, setResetting] = useState<User | null>(null);
  const [resetLoading, setResetLoading] = useState(false);

  const [createForm] = Form.useForm<CreateValues>();
  const [editForm] = Form.useForm<EditValues>();
  const [resetForm] = Form.useForm<ResetValues>();

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const response = await listUsers();
      setUsers(response.items);
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "读取账号列表失败");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  async function handleCreate(values: CreateValues) {
    setCreateLoading(true);
    setError(null);
    try {
      const user = await createUser({
        username: values.username,
        display_name: values.display_name,
        password: values.password,
        tags: values.tags,
      });
      setNotice(
        `已创建账号 ${user.username}（${user.tags
          .map((tag) => ROLE_LABELS[tag])
          .join(" + ")}）`,
      );
      setCreateOpen(false);
      createForm.resetFields();
      await load();
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "创建账号失败");
    } finally {
      setCreateLoading(false);
    }
  }

  async function handleEdit(values: EditValues) {
    if (!editing) {
      return;
    }
    setEditLoading(true);
    setError(null);
    try {
      await updateUser(editing.id, values);
      setNotice(`已更新馆员 ${editing.username}`);
      setEditing(null);
      await load();
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "更新账号失败");
    } finally {
      setEditLoading(false);
    }
  }

  async function handleReset(values: ResetValues) {
    if (!resetting) {
      return;
    }
    setResetLoading(true);
    setError(null);
    try {
      await updateUser(resetting.id, { password: values.password });
      setNotice(`已重置 ${resetting.username} 的密码，原会话已失效`);
      setResetting(null);
      resetForm.resetFields();
      await load();
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "重置密码失败");
    } finally {
      setResetLoading(false);
    }
  }

  async function handleDelete(user: User) {
    setError(null);
    try {
      await deleteUser(user.id);
      setNotice(`已删除账号 ${user.username}`);
      await load();
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "删除账号失败");
    }
  }

  const columns: TableColumnsType<User> = [
    {
      title: "用户名",
      dataIndex: "username",
      render: (value: string) => <Text strong>{value}</Text>,
    },
    {
      title: "显示名称",
      dataIndex: "display_name",
    },
    {
      title: "用户编码",
      dataIndex: "user_code",
      render: (value: string | null) =>
        value ? <Text code>{value}</Text> : <Text type="secondary">—</Text>,
    },
    {
      title: "权限标签",
      dataIndex: "tags",
      render: (value: UserRole[]) => (
        <Space size={4} wrap>
          {value.map((tag) => (
            <Tag key={tag} color={ROLE_COLORS[tag]}>
              {ROLE_LABELS[tag]}
            </Tag>
          ))}
        </Space>
      ),
    },
    {
      title: "状态",
      dataIndex: "status",
      render: (value: User["status"]) =>
        value === "active" ? (
          <Tag color="green">启用</Tag>
        ) : (
          <Tag color="red">停用</Tag>
        ),
    },
    {
      title: "最近登录",
      dataIndex: "last_login_at",
      render: (value: string | null) => (
        <Text type="secondary">{formatTime(value)}</Text>
      ),
    },
    {
      title: "操作",
      key: "actions",
      width: 280,
      render: (_, record) => (
        <Space size="small" wrap>
          {record.id === currentUser.id && <Tag color="blue">当前账号</Tag>}
          <Button
            size="small"
            onClick={() => {
              setEditing(record);
              editForm.setFieldsValue({
                display_name: record.display_name,
                tags: record.tags,
              });
            }}
          >
            编辑
          </Button>
          {record.id !== currentUser.id && (
            <>
              <Button
                size="small"
                onClick={() => {
                  setResetting(record);
                  resetForm.resetFields();
                }}
              >
                重置密码
              </Button>
              <Popconfirm
                title={`删除账号 ${record.username}？`}
                description="账号会被停用并立即退出所有会话。"
                okText="删除"
                cancelText="取消"
                okButtonProps={{ danger: true }}
                onConfirm={() => void handleDelete(record)}
              >
                <Button size="small" danger>
                  删除
                </Button>
              </Popconfirm>
            </>
          )}
        </Space>
      ),
    },
  ];

  return (
    <div className="dashboard">
      <div className="section-heading">
        <div>
          <Title level={3}>账号管理</Title>
          <Paragraph type="secondary">
            系统管理员可以创建系统管理员、图书馆员、图书管理员和读者账号，并编辑显示名称、重置密码或删除账号。删除为停用，不会破坏历史日志。
          </Paragraph>
        </div>
        <Button type="primary" onClick={() => setCreateOpen(true)}>
          新建账号
        </Button>
      </div>

      {notice && (
        <Alert
          type="success"
          showIcon
          closable
          message={notice}
          onClose={() => setNotice(null)}
          className="stack"
        />
      )}
      {error && (
        <Alert
          type="error"
          showIcon
          closable
          message={error}
          onClose={() => setError(null)}
          className="stack"
        />
      )}

      <Card className="table-card">
        <Table<User>
          rowKey="id"
          loading={loading}
          columns={columns}
          dataSource={users}
          pagination={{ pageSize: 8, hideOnSinglePage: true }}
          locale={{ emptyText: "还没有账号，点击右上角“新建账号”。" }}
        />
      </Card>

      <Modal
        title="新建账号"
        open={createOpen}
        onCancel={() => {
          setCreateOpen(false);
          createForm.resetFields();
        }}
        onOk={() => createForm.submit()}
        confirmLoading={createLoading}
        okText="创建"
        cancelText="取消"
        destroyOnHidden
      >
        <Form<CreateValues>
          form={createForm}
          layout="vertical"
          requiredMark={false}
          onFinish={(values) => void handleCreate(values)}
        >
          <Form.Item
            label="用户名"
            name="username"
            rules={[
              { required: true, message: "请输入用户名" },
              { min: 3, max: 32, message: "用户名长度 3–32 个字符" },
              {
                pattern: /^[A-Za-z0-9._-]+$/,
                message: "只能使用字母、数字、点、下划线或连字符",
              },
            ]}
          >
            <Input autoComplete="off" placeholder="例如 librarian1" />
          </Form.Item>
          <Form.Item
            label="显示名称"
            name="display_name"
            rules={[{ required: true, message: "请输入显示名称" }]}
          >
            <Input placeholder="例如 馆员一号" />
          </Form.Item>
          <Form.Item
            label="权限标签（可多选）"
            name="tags"
            initialValue={["librarian"]}
            rules={[{ required: true, message: "请至少选择一个标签" }]}
          >
            <Select
              mode="multiple"
              options={[
                { value: "librarian", label: "图书馆员 · 采编/编辑/导出/查询" },
                { value: "book_manager", label: "图书管理员 · 借还/保留/导出/查询" },
                { value: "reader", label: "读者 · 仅查询" },
                { value: "admin", label: "系统管理员 · 仅账号管理" },
              ]}
            />
          </Form.Item>
          <Form.Item
            label="初始密码"
            name="password"
            rules={[
              { required: true, message: "请设置初始密码" },
              { min: 12, message: "密码至少 12 个字符" },
            ]}
          >
            <Input.Password autoComplete="new-password" />
          </Form.Item>
          <Form.Item
            label="确认密码"
            name="confirm_password"
            dependencies={["password"]}
            rules={[
              { required: true, message: "请再次输入密码" },
              ({ getFieldValue }) => ({
                validator(_, value) {
                  if (!value || getFieldValue("password") === value) {
                    return Promise.resolve();
                  }
                  return Promise.reject(new Error("两次输入的密码不一致"));
                },
              }),
            ]}
          >
            <Input.Password autoComplete="new-password" />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        title={`编辑账号 ${editing?.username ?? ""}`}
        open={Boolean(editing)}
        onCancel={() => setEditing(null)}
        onOk={() => editForm.submit()}
        confirmLoading={editLoading}
        okText="保存"
        cancelText="取消"
        destroyOnHidden
      >
        <Form<EditValues>
          form={editForm}
          layout="vertical"
          requiredMark={false}
          onFinish={(values) => void handleEdit(values)}
        >
          <Form.Item
            label="显示名称"
            name="display_name"
            rules={[{ required: true, message: "请输入显示名称" }]}
          >
            <Input />
          </Form.Item>
          <Form.Item
            label="权限标签（可多选）"
            name="tags"
            rules={[{ required: true, message: "请至少选择一个标签" }]}
          >
            <Select
              mode="multiple"
              options={[
                { value: "librarian", label: "图书馆员 · 采编/编辑/导出/查询" },
                { value: "book_manager", label: "图书管理员 · 借还/保留/导出/查询" },
                { value: "reader", label: "读者 · 仅查询" },
                { value: "admin", label: "系统管理员 · 仅账号管理" },
              ]}
            />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        title={`重置密码 ${resetting?.username ?? ""}`}
        open={Boolean(resetting)}
        onCancel={() => setResetting(null)}
        onOk={() => resetForm.submit()}
        confirmLoading={resetLoading}
        okText="重置"
        cancelText="取消"
        destroyOnHidden
      >
        <Alert
          type="warning"
          showIcon
          message="重置后该账号所有会话立即失效，需要重新登录。"
          className="stack"
        />
        <Form<ResetValues>
          form={resetForm}
          layout="vertical"
          requiredMark={false}
          onFinish={(values) => void handleReset(values)}
        >
          <Form.Item
            label="新密码"
            name="password"
            rules={[
              { required: true, message: "请输入新密码" },
              { min: 12, message: "密码至少 12 个字符" },
            ]}
          >
            <Input.Password autoComplete="new-password" />
          </Form.Item>
          <Form.Item
            label="确认新密码"
            name="confirm_password"
            dependencies={["password"]}
            rules={[
              { required: true, message: "请再次输入密码" },
              ({ getFieldValue }) => ({
                validator(_, value) {
                  if (!value || getFieldValue("password") === value) {
                    return Promise.resolve();
                  }
                  return Promise.reject(new Error("两次输入的密码不一致"));
                },
              }),
            ]}
          >
            <Input.Password autoComplete="new-password" />
          </Form.Item>
        </Form>
      </Modal>
    </div>
  );
}
