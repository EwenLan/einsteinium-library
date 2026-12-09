import { useEffect, useRef, useState } from "react";
import { Button } from "antd-mobile";
import {
  BrowserMultiFormatReader,
  type IScannerControls,
} from "@zxing/browser";
import { BarcodeFormat, DecodeHintType } from "@zxing/library";
import { containsIsbn } from "@elib/shared";

interface ScannerProps {
  onDetected: (text: string) => void;
  onClose: () => void;
  onNotify: (text: string, kind?: "success" | "error") => void;
}

const hints = new Map<DecodeHintType, unknown>();
// 书名条码旁边经常有微信群二维码；ISBN 扫描器只接受 EAN-13，
// 避免 ZXing 先解出二维码 URL 并把它当成 ISBN。
hints.set(DecodeHintType.POSSIBLE_FORMATS, [BarcodeFormat.EAN_13]);
hints.set(DecodeHintType.TRY_HARDER, true);

export default function Scanner({
  onDetected,
  onClose,
  onNotify,
}: ScannerProps) {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const controlsRef = useRef<IScannerControls | null>(null);
  const onDetectedRef = useRef(onDetected);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const [ready, setReady] = useState(false);
  const [cameraError, setCameraError] = useState<string | null>(null);
  const [torchOn, setTorchOn] = useState(false);
  const [decodingPhoto, setDecodingPhoto] = useState(false);
  const [scanError, setScanError] = useState<string | null>(null);

  const secureContext = window.isSecureContext;

  useEffect(() => {
    onDetectedRef.current = onDetected;
  }, [onDetected]);

  useEffect(() => {
    if (!secureContext) {
      return;
    }

    const video = videoRef.current;
    if (!video) {
      return;
    }

    let cancelled = false;
    let handled = false;
    const markReady = () => {
      if (!cancelled && video.videoWidth > 0) {
        setReady(true);
      }
    };
    video.addEventListener("loadedmetadata", markReady);
    video.addEventListener("playing", markReady);
    const reader = new BrowserMultiFormatReader(hints, {
      delayBetweenScanAttempts: 150,
    });

    reader
      .decodeFromConstraints(
        { video: { facingMode: { ideal: "environment" } }, audio: false },
        video,
        (result, _error, callbackControls) => {
          controlsRef.current = callbackControls;
          if (!handled && result) {
            const text = result.getText();
            // 理论上 hints 已排除 QR；这里再兜底一次，避免把二维码/网址
            // 当成 ISBN 送进规范化逻辑。
            if (!containsIsbn(text)) {
              setScanError("识别到二维码或非图书条码，请对准书背的 ISBN 条形码");
              return;
            }
            handled = true;
            setScanError(null);
            // 不在识别回调里 stop 摄像头：导航到结果页由卸载清理负责。
            // 如果直接 stop，查询尚未完成时页面会停在黑屏取景框。
            try {
              navigator.vibrate?.(40);
            } catch {
              // 部分浏览器会拒绝振动；不影响扫描结果。
            }
            try {
              onDetectedRef.current(text);
            } catch (error) {
              setScanError(
                error instanceof Error ? error.message : "识别成功，但打开结果页失败",
              );
            }
          }
        },
      )
      .then((controls) => {
        if (cancelled) {
          controls.stop();
          return;
        }
        controlsRef.current = controls;
        markReady();
        // 部分手机会给出已停止/全黑的视频轨；8 秒内没有画面尺寸就降级。
        window.setTimeout(() => {
          if (cancelled) {
            return;
          }
          const currentVideo = videoRef.current;
          if (currentVideo && currentVideo.videoWidth === 0) {
            setCameraError("摄像头画面没有启动，请改用拍照识别或检查权限");
          }
        }, 8000);
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          setCameraError(
            error instanceof Error ? error.message : "无法启动摄像头",
          );
        }
      });

    return () => {
      cancelled = true;
      video.removeEventListener("loadedmetadata", markReady);
      video.removeEventListener("playing", markReady);
      controlsRef.current?.stop();
      controlsRef.current = null;
    };
  }, [secureContext]);

  async function toggleTorch() {
    const controls = controlsRef.current;
    if (!controls?.switchTorch) {
      onNotify("当前浏览器不支持手电筒", "error");
      return;
    }
    try {
      await controls.switchTorch(!torchOn);
      setTorchOn((current) => !current);
    } catch {
      onNotify("手电筒不可用", "error");
    }
  }

  async function handlePhoto(file: File) {
    setDecodingPhoto(true);
    setScanError(null);
    const objectUrl = URL.createObjectURL(file);
    try {
      const reader = new BrowserMultiFormatReader(hints);
      const result = await Promise.race([
        reader.decodeFromImageUrl(objectUrl),
        new Promise<never>((_, reject) => {
          window.setTimeout(
            () => reject(new Error("图片识别超时，请重试或改用手工输入")),
            8000,
          );
        }),
      ]);
      if (!containsIsbn(result.getText())) {
        setScanError(
          "图片里识别到二维码或非图书条码，请对准书背的 ISBN 条形码重拍",
        );
        return;
      }
      try {
        navigator.vibrate?.(40);
      } catch {
        // 忽略振动权限错误。
      }
      // 与实时扫码一致：不在这里 stop，交给结果页切换时的卸载清理。
      onDetectedRef.current(result.getText());
    } catch (error) {
      const message =
        error instanceof Error && error.message
          ? `图片识别失败：${error.message}`
          : "图片里没有识别到 ISBN 条码，请靠近一点重拍";
      setScanError(message);
      onNotify("图片里没有识别到 ISBN 条码，请靠近一点重拍", "error");
    } finally {
      URL.revokeObjectURL(objectUrl);
      setDecodingPhoto(false);
    }
  }

  const showFallback = !secureContext || Boolean(cameraError);

  return (
    <div className="scanner">
      {!showFallback && (
        <video
          ref={videoRef}
          className="scanner-video"
          autoPlay
          muted
          playsInline
        />
      )}

      {!showFallback && !ready && (
        <div className="scanner-loading" role="status">
          <span className="scanner-spinner" aria-hidden="true" />
          <strong>正在启动摄像头…</strong>
          <small>首次使用请在浏览器提示中允许相机权限</small>
        </div>
      )}

      <div className="scanner-top">
        <button type="button" className="scanner-close" onClick={onClose}>
          ×
        </button>
        <span className="scanner-title">扫描 ISBN 条码</span>
        <span className="scanner-spacer" />
      </div>

      {!showFallback && (
        <>
          <div className="scanner-frame" aria-hidden="true">
            <span className="scan-corner tl" />
            <span className="scan-corner tr" />
            <span className="scan-corner bl" />
            <span className="scan-corner br" />
            {ready && <span className="scan-line" />}
          </div>
          <p className="scanner-tip">
            {ready
              ? "把书背的 ISBN 条码放进框内（不是旁边的二维码）"
              : "正在启动摄像头…"}
          </p>
          <p className="scanner-auto-note">识别成功后将自动录入书目</p>
        </>
      )}

      {showFallback && (
        <div className="scanner-fallback">
          <div className="scanner-fallback-icon">⌁</div>
          <h2>{secureContext ? "摄像头没有启动" : "HTTP 下无法实时取景"}</h2>
          <p>
            {secureContext
              ? cameraError ?? "请检查浏览器权限，或改用拍照识别。"
              : "浏览器只在 HTTPS 或 localhost 下开放摄像头。你仍然可以拍照识别，或返回手工输入 ISBN。"}
          </p>
        </div>
      )}

      {scanError && (
        <div className="scanner-error" role="alert">
          {scanError}
        </div>
      )}

      <div className="scanner-actions">
        <Button
          block
          size="large"
          color="primary"
          loading={decodingPhoto}
          onClick={() => fileInputRef.current?.click()}
        >
          拍照识别
        </Button>
        <div className="scanner-action-row">
          <Button
            block
            fill="outline"
            className="scanner-secondary"
            onClick={() => void toggleTorch()}
            disabled={showFallback}
          >
            {torchOn ? "关闭手电筒" : "手电筒"}
          </Button>
          <Button
            block
            fill="outline"
            className="scanner-secondary"
            onClick={onClose}
          >
            手工输入
          </Button>
        </div>
      </div>

      <input
        ref={fileInputRef}
        className="visually-hidden"
        type="file"
        accept="image/*"
        capture="environment"
        aria-label="拍照识别 ISBN"
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (file) {
            void handlePhoto(file);
          }
        }}
      />
    </div>
  );
}
