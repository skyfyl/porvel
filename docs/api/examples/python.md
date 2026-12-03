# Python 调用示例

推荐使用 `httpx`（同时原生支持 HTTP Proxy 与 SOCKS5，安装 `pip install "httpx[socks]"`）。

```bash
export PORVEL_EXT_URL="http://192.168.1.100:8766"
```

---

## 1. 完整 Python 代理池客户端（`httpx` + 自动避障重试）

```python
import os
from typing import Any, Optional, TypeVar
import httpx

T = TypeVar("T")


class PorvelApiError(RuntimeError):
    def __init__(self, status: int, code: str, message: str, request_id: str, details: dict[str, Any]):
        super().__init__(f"[{code}] {message} (HTTP {status}, req={request_id})")
        self.status = status
        self.code = code
        self.request_id = request_id
        self.details = details


class PorvelClient:
    """Porvel 外部代理 API 客户端（控制面强制 trust_env=False 绕过系统代理）。"""

    def __init__(self, base_url: Optional[str] = None, timeout: float = 5.0):
        self.base_url = (base_url or os.environ.get("PORVEL_EXT_URL", "http://127.0.0.1:8766")).rstrip("/")
        # 关键：控制面直连局域网，不走本机环境变量 HTTP_PROXY
        self._ctrl = httpx.Client(base_url=self.base_url, timeout=timeout, trust_env=False)

    def _call(self, method: str, path: str, **kwargs: Any) -> Any:
        resp = self._ctrl.request(method, path, **kwargs)
        payload = resp.json()
        if not resp.is_success or payload.get("error"):
            err = payload.get("error") or {}
            meta = payload.get("meta") or {}
            raise PorvelApiError(
                status=resp.status_code,
                code=err.get("code", "HTTP_ERROR"),
                message=err.get("message", f"HTTP {resp.status_code}"),
                request_id=meta.get("request_id", "unknown"),
                details=err.get("details") or {},
            )
        return payload["data"]

    def healthz(self) -> dict[str, Any]:
        resp = self._ctrl.get("/healthz")
        resp.raise_for_status()
        return resp.json()

    def stats(self) -> dict[str, Any]:
        return self._call("GET", "/ext/v1/stats")

    def list_proxies(self, **params: Any) -> dict[str, Any]:
        clean = {k: v for k, v in params.items() if v is not None}
        return self._call("GET", "/ext/v1/proxies", params=clean)

    def pick(
        self,
        *,
        strategy: str = "lowest_latency",
        count: int = 1,
        session_key: Optional[str] = None,
        regions: Optional[list[str]] = None,
        airports: Optional[list[str]] = None,
        protocols: Optional[list[str]] = None,
        exclude_ports: Optional[list[int]] = None,
        max_latency_ms: Optional[int] = None,
        healthy_only: bool = True,
        fallback_unchecked: bool = True,
        host_mode: str = "auto",
    ) -> dict[str, Any]:
        body: dict[str, Any] = {
            "strategy": strategy,
            "count": count,
            "healthy_only": healthy_only,
            "fallback_unchecked": fallback_unchecked,
            "host_mode": host_mode,
        }
        if session_key:
            body["session_key"] = session_key
        if regions:
            body["regions"] = regions
        if airports:
            body["airports"] = airports
        if protocols:
            body["protocols"] = protocols
        if exclude_ports:
            body["exclude_ports"] = exclude_ports
        if max_latency_ms is not None:
            body["max_latency_ms"] = max_latency_ms
        return self._call("POST", "/ext/v1/proxies/pick", json=body)

    def report_failure(
        self,
        port: int,
        reason: str = "request_failed",
        cooldown_seconds: Optional[int] = None,
        trigger_health_check: bool = True,
    ) -> dict[str, Any]:
        body: dict[str, Any] = {
            "reason": reason[:128],
            "trigger_health_check": trigger_health_check,
        }
        if cooldown_seconds is not None:
            body["cooldown_seconds"] = cooldown_seconds
        return self._call("POST", f"/ext/v1/proxies/{port}/report-failure", json=body)

    def report_success(self, port: int) -> dict[str, Any]:
        return self._call("POST", f"/ext/v1/proxies/{port}/report-success")

    def fetch_with_auto_retry(
        self,
        target_url: str,
        *,
        use_socks5: bool = False,
        regions: Optional[list[str]] = None,
        strategy: str = "lowest_latency",
        session_key: Optional[str] = None,
        max_attempts: int = 3,
        request_timeout: float = 15.0,
    ) -> httpx.Response:
        """自动选路并通过 HTTP 或 SOCKS5 代理请求目标 URL，失败自动上报冷却并换端点重试。"""
        tried: list[int] = []
        last_exc: Optional[Exception] = None

        for _ in range(max_attempts):
            picked = self.pick(
                strategy=strategy,
                session_key=session_key,
                regions=regions,
                exclude_ports=tried,
            )
            proxy = picked["proxy"]
            port = proxy["port"]
            tried.append(port)

            proxy_url = proxy["socks5_proxy"] if use_socks5 else proxy["http_proxy"]
            try:
                with httpx.Client(proxy=proxy_url, timeout=request_timeout, trust_env=False) as c:
                    resp = c.get(target_url)
                    if resp.status_code in (407, 502, 503, 504):
                        raise httpx.ProxyError(f"Proxy upstream HTTP {resp.status_code}")
                    return resp
            except (httpx.TimeoutException, httpx.TransportError, httpx.ProxyError) as exc:
                last_exc = exc
                try:
                    self.report_failure(port, reason=type(exc).__name__, trigger_health_check=True)
                except PorvelApiError:
                    pass

        assert last_exc is not None
        raise last_exc

    def close(self) -> None:
        self._ctrl.close()


if __name__ == "__main__":
    client = PorvelClient()
    try:
        print("Health:", client.healthz())
        print("Stats:", client.stats()["total_active_ports"], "active ports")

        # 1. 通过 HTTP 代理请求外网出口 IP
        r_http = client.fetch_with_auto_retry(
            "https://api.ipify.org?format=json",
            regions=["HK"],
            use_socks5=False,
        )
        print("HTTP egress:", r_http.json())

        # 2. 通过 SOCKS5 代理请求外网出口 IP（会话粘性）
        r_s5 = client.fetch_with_auto_retry(
            "https://api.ipify.org?format=json",
            regions=["US"],
            strategy="sticky",
            session_key="agent-demo-01",
            use_socks5=True,
        )
        print("SOCKS5 egress:", r_s5.json())
    except PorvelApiError as e:
        if e.code == "NO_PROXY_AVAILABLE":
            print("暂无可用代理，预计最早恢复时间:", e.details.get("earliest_recovery_at"))
        else:
            print("API 调用失败:", e)
    finally:
        client.close()
```

---

## 2. 使用标准 `requests` 库的极简片段

```python
import os
import requests

base = os.environ.get("PORVEL_EXT_URL", "http://127.0.0.1:8766").rstrip("/")

# 控制面直连（不走环境变量代理）
ctrl = requests.Session()
ctrl.trust_env = False

picked = ctrl.get(f"{base}/ext/v1/proxies/pick", params={"region": "HK"}, timeout=5).json()["data"]["proxy"]
proxy_url = picked["http_proxy"]  # 或使用 socks5h:// 替换 socks5:// 以走远端 DNS

resp = requests.get(
    "https://api.ipify.org?format=json",
    proxies={"http": proxy_url, "https": proxy_url},
    timeout=15,
)
print("Port:", picked["port"], "Egress:", resp.json())
```
