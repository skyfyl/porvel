# cURL 调用示例

所有示例均通过环境变量配置服务地址，并使用 `--noproxy '*'` 确保局域网控制面请求不被本机其他代理软件劫持。

```bash
# 按需替换为 Porvel 宿主机地址（本机用 127.0.0.1，局域网用 LAN IP）
export PORVEL_EXT_URL="http://192.168.1.100:8766"
```

---

## 1. 服务探活（`/healthz`）

```bash
curl -sS --noproxy '*' "${PORVEL_EXT_URL}/healthz"
```

---

## 2. 查询代理池统计与上游源列表

```bash
# 查询全局协议与地区分布统计
curl -sS --noproxy '*' "${PORVEL_EXT_URL}/ext/v1/stats"

# 查询已启用上游源摘要（不含订阅 URL）
curl -sS --noproxy '*' "${PORVEL_EXT_URL}/ext/v1/airports"
```

---

## 3. 多维筛选查询代理列表

```bash
# 查询香港或新加坡、协议为 vless/hysteria2、按延迟升序的前 20 个代理
curl -sS --noproxy '*' \
  "${PORVEL_EXT_URL}/ext/v1/proxies?region=HK,SG&protocol=vless,hysteria2&sort=latency_asc&page=1&page_size=20"

# 查询指定上游代号 A02 中延迟 <= 300ms 且已测通的代理
curl -sS --noproxy '*' \
  "${PORVEL_EXT_URL}/ext/v1/proxies?airport=A02&healthy_only=true&max_latency_ms=300"

# 查询单个端口详情
curl -sS --noproxy '*' "${PORVEL_EXT_URL}/ext/v1/proxies/20051"
```

---

## 4. 智能挑选代理（GET 与 POST）

```bash
# 策略 1：最低延迟挑选 1 个香港端点（GET 快捷版）
curl -sS --noproxy '*' \
  "${PORVEL_EXT_URL}/ext/v1/proxies/pick?region=HK&strategy=lowest_latency"

# 策略 2：轮询批量挑选 3 个端点
curl -sS --noproxy '*' \
  "${PORVEL_EXT_URL}/ext/v1/proxies/pick?strategy=round_robin&count=3"

# 策略 3：会话粘性挑选美国或日本端点并排除已失败端口（POST 复杂条件版）
curl -sS --noproxy '*' -X POST \
  "${PORVEL_EXT_URL}/ext/v1/proxies/pick" \
  -H "Content-Type: application/json" \
  -d '{
    "strategy": "sticky",
    "session_key": "task-session-001",
    "regions": ["US", "JP"],
    "exclude_ports": [20051, 20052],
    "count": 1
  }'
```

---

## 5. 一键挑选并直接通过 HTTP / SOCKS5 代理访问外网

```bash
# 提取挑选出的 http_proxy 与 host:port（需要 jq）
PICK_JSON=$(curl -sS --noproxy '*' \
  "${PORVEL_EXT_URL}/ext/v1/proxies/pick?region=HK&strategy=lowest_latency")

HTTP_PROXY_URL=$(echo "$PICK_JSON" | jq -r '.data.proxy.http_proxy')
SOCKS5_ADDR=$(echo "$PICK_JSON" | jq -r '"\(.data.proxy.host):\(.data.proxy.port)"')
PORT=$(echo "$PICK_JSON" | jq -r '.data.proxy.port')

echo "Selected port=${PORT}, http=${HTTP_PROXY_URL}"

# 使用 HTTP Proxy 访问目标地址
curl -sS -m 15 -x "${HTTP_PROXY_URL}" "https://api.ipify.org?format=json"

# 使用同一端口的 SOCKS5 Proxy（远端 DNS 解析）访问目标地址
curl -sS -m 15 --socks5-hostname "${SOCKS5_ADDR}" "https://api.ipify.org?format=json"
```

---

## 6. 上报失效冷却与恢复成功

```bash
# 上报端口 20051 失效（触发指数退避冷却，并异步触发去重后台健康检测）
curl -sS --noproxy '*' -X POST \
  "${PORVEL_EXT_URL}/ext/v1/proxies/20051/report-failure" \
  -H "Content-Type: application/json" \
  -d '{"reason":"connect_timeout","cooldown_seconds":120,"trigger_health_check":true}'

# 上报端口 20051 调用成功（立即清除冷却）
curl -sS --noproxy '*' -X POST \
  "${PORVEL_EXT_URL}/ext/v1/proxies/20051/report-success"
```

---

## 7. 典型错误响应示例（查看 HTTP 状态码与业务错误码）

```bash
# 示例：strategy=sticky 但缺少 session_key -> 返回 HTTP 400 INVALID_PARAM
curl -i -sS --noproxy '*' \
  "${PORVEL_EXT_URL}/ext/v1/proxies/pick?strategy=sticky"
```
