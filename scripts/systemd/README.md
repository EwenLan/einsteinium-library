# systemd user service

1. 构建 release：

   ```bash
   cargo build --release -p elib-server
   ```

2. 写入令牌（0600）：

   ```bash
   mkdir -p ~/.config
   printf 'ELIB_MCP_TOKEN=%s\n' "$(openssl rand -hex 24)" > ~/.config/elib.env
   chmod 600 ~/.config/elib.env
   ```

3. 安装并启用：

   ```bash
   mkdir -p ~/.config/systemd/user
   cp scripts/systemd/elib.service ~/.config/systemd/user/
   systemctl --user daemon-reload
   systemctl --user enable --now elib.service
   loginctl enable-linger "$USER"
   ```

4. 查看：

   ```bash
   systemctl --user status elib.service
   journalctl --user -u elib.service -f
   ```
