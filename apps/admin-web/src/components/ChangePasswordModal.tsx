import { useEffect, useState } from "react";
import { Alert, Form, Input, Modal } from "antd";
import { changePassword, ApiError } from "@elib/api-client";

interface ChangePasswordValues {
  current_password: string;
  new_password: string;
  confirm_password: string;
}

interface ChangePasswordModalProps {
  open: boolean;
  onClose: () => void;
  onChanged: () => void;
}

export default function ChangePasswordModal({
  open,
  onClose,
  onChanged,
}: ChangePasswordModalProps) {
  const [form] = Form.useForm<ChangePasswordValues>();
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      form.resetFields();
      setError(null);
    }
  }, [open, form]);

  async function handleOk() {
    try {
      const values = await form.validateFields();
      setLoading(true);
      setError(null);
      await changePassword(values.current_password, values.new_password);
      onChanged();
      onClose();
    } catch (reason) {
      if (reason instanceof ApiError) {
        setError(reason.message);
      } else if (
        typeof reason === "object" &&
        reason !== null &&
        "errorFields" in reason
      ) {
        // Form 校验失败，错误已显示在字段上。
      } else {
        setError("修改密码失败，请稍后重试");
      }
    } finally {
      setLoading(false);
    }
  }

  return (
    <Modal
      title="修改密码"
      open={open}
      onCancel={onClose}
      onOk={() => void handleOk()}
      okText="确认修改"
      cancelText="取消"
      confirmLoading={loading}
      destroyOnHidden
    >
      <Alert
        type="info"
        showIcon
        message="修改成功后所有会话会被注销，需要重新登录。"
        className="stack"
      />
      {error && <Alert type="error" showIcon message={error} className="stack" />}
      <Form<ChangePasswordValues> form={form} layout="vertical" requiredMark={false}>
        <Form.Item
          label="当前密码"
          name="current_password"
          rules={[{ required: true, message: "请输入当前密码" }]}
        >
          <Input.Password autoComplete="current-password" />
        </Form.Item>
        <Form.Item
          label="新密码"
          name="new_password"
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
          dependencies={["new_password"]}
          rules={[
            { required: true, message: "请再次输入新密码" },
            ({ getFieldValue }) => ({
              validator(_, value) {
                if (!value || getFieldValue("new_password") === value) {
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
  );
}
