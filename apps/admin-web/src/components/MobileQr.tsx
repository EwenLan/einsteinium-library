import { useEffect, useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import { Typography } from "antd";
import { getHealth } from "@elib/api-client";

const { Text } = Typography;

interface MobileQrProps {
  size?: number;
}

export default function MobileQr({ size = 132 }: MobileQrProps) {
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState(false);

  useEffect(() => {
    let cancelled = false;
    getHealth()
      .then((health) => {
        if (!cancelled) {
          setUrl(health.lan_url);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setError(true);
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  if (error) {
    return <Text type="secondary">暂时无法读取手机端地址</Text>;
  }
  if (!url) {
    return <div className="qr-placeholder" style={{ width: size, height: size }} />;
  }

  return (
    <div className="mobile-qr">
      <div className="qr-frame">
        <QRCodeSVG value={url} size={size} level="M" includeMargin />
      </div>
      <Text className="qr-url" copyable={{ text: url }}>
        {url}
      </Text>
    </div>
  );
}
