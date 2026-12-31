use super::{Remote, Result};
use serde::Serialize;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

// 首次采样（含 0.25s 间隔以直接给出首帧 CPU/网速），后续走零 sleep 差分采样。
pub(super) const SAMPLE: &str = r#"sh -c '
export LC_ALL=C
head -n 1 /proc/stat
grep -E "^(MemTotal|MemAvailable):" /proc/meminfo
df -Pk / | tail -n 1
cat /proc/loadavg /proc/uptime
echo @NET0
cat /proc/net/dev 2>/dev/null || true
echo @END0
sleep 0.25
head -n 1 /proc/stat
cat /proc/uptime
echo @NET1
cat /proc/net/dev 2>/dev/null || true
echo @END1
echo @SWAP
grep -E "^(SwapTotal|SwapFree):" /proc/meminfo 2>/dev/null || true
echo @ENDSWAP
echo @DISKS
df -PkT 2>/dev/null | tail -n +2 || true
echo @ENDDISKS
echo @PROCS
ps -eo pid,user,%cpu,%mem,comm --sort=-%cpu 2>/dev/null | head -n 9 || true
echo @ENDPROCS
echo @PROCS_MEM
ps -eo pid,user,%cpu,%mem,comm --sort=-%mem 2>/dev/null | head -n 9 || true
echo @ENDPROCS_MEM
echo @PORTS
(ss -tulpn 2>/dev/null || netstat -tulpn 2>/dev/null) | head -n 25 || true
echo @ENDPORTS
'"#;

// 零 sleep 高频采样（复用上次快照计算 CPU/网速差分，并复带缓存的磁盘/端口数据）。
const SAMPLE_FAST: &str = r#"sh -c '
export LC_ALL=C
head -n 1 /proc/stat
grep -E "^(MemTotal|MemAvailable):" /proc/meminfo
df -Pk / | tail -n 1
cat /proc/loadavg /proc/uptime
echo @NET0
cat /proc/net/dev 2>/dev/null || true
echo @END0
echo @SWAP
grep -E "^(SwapTotal|SwapFree):" /proc/meminfo 2>/dev/null || true
echo @ENDSWAP
echo @PROCS
ps -eo pid,user,%cpu,%mem,comm --sort=-%cpu 2>/dev/null | head -n 9 || true
echo @ENDPROCS
echo @PROCS_MEM
ps -eo pid,user,%cpu,%mem,comm --sort=-%mem 2>/dev/null | head -n 9 || true
echo @ENDPROCS_MEM
'"#;

// 零 sleep 全量采样（每 10s 刷新一次磁盘分区和监听端口，同样不阻塞远端 sleep）。
const SAMPLE_FULL_NOSLEEP: &str = r#"sh -c '
export LC_ALL=C
head -n 1 /proc/stat
grep -E "^(MemTotal|MemAvailable):" /proc/meminfo
df -Pk / | tail -n 1
cat /proc/loadavg /proc/uptime
echo @NET0
cat /proc/net/dev 2>/dev/null || true
echo @END0
echo @SWAP
grep -E "^(SwapTotal|SwapFree):" /proc/meminfo 2>/dev/null || true
echo @ENDSWAP
echo @DISKS
df -PkT 2>/dev/null | tail -n +2 || true
echo @ENDDISKS
echo @PROCS
ps -eo pid,user,%cpu,%mem,comm --sort=-%cpu 2>/dev/null | head -n 9 || true
echo @ENDPROCS
echo @PROCS_MEM
ps -eo pid,user,%cpu,%mem,comm --sort=-%mem 2>/dev/null | head -n 9 || true
echo @ENDPROCS_MEM
echo @PORTS
(ss -tulpn 2>/dev/null || netstat -tulpn 2>/dev/null) | head -n 25 || true
echo @ENDPORTS
'"#;

const DELTA_CACHE_TTL: Duration = Duration::from_secs(30);
const SLOW_SECTION_TTL: Duration = Duration::from_secs(10);

#[derive(Clone, Debug)]
pub(crate) struct MonitorCache {
    cpu_ticks: (u64, u64),
    net: Option<(u64, u64)>,
    uptime: f64,
    sampled_at: Instant,
    slow_at: Instant,
    disks: Vec<DiskUsage>,
    ports: Vec<PortInfo>,
}

pub(super) const SYSINFO: &str = r#"sh -c '
export LC_ALL=C
printf "HOST="
hostname 2>/dev/null || uname -n 2>/dev/null || true
printf "OS="
(grep -m 1 "^PRETTY_NAME=" /etc/os-release 2>/dev/null | cut -d= -f2- | tr -d "\"") || uname -o 2>/dev/null || echo Linux
printf "KERNEL="
uname -sr 2>/dev/null || true
printf "ARCH="
uname -m 2>/dev/null || true
printf "CORES="
(nproc 2>/dev/null || grep -c "^processor" /proc/cpuinfo 2>/dev/null || echo 0)
printf "CPU="
(grep -m 1 -E "^(model name|Hardware|Processor)" /proc/cpuinfo 2>/dev/null | cut -d: -f2- | sed "s/^ *//") || true
printf "IPS="
(hostname -I 2>/dev/null || ip -4 -o addr show scope global 2>/dev/null | awk "{print \$4}" | cut -d/ -f1 | tr "\n" " ") || true
echo
'"#;

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiskUsage {
    pub(super) mount: String,
    pub(super) fs_type: String,
    pub(super) size_kb: u64,
    pub(super) used_kb: u64,
    pub(super) used_pct: f64,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub(super) pid: u32,
    pub(super) user: String,
    pub(super) cpu: f64,
    pub(super) mem: f64,
    pub(super) command: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PortInfo {
    pub(super) proto: String,
    pub(super) address: String,
    pub(super) process: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServiceInfo {
    pub(super) unit: String,
    pub(super) load: String,
    pub(super) active: String,
    pub(super) sub: String,
    pub(super) description: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub(super) hostname: String,
    pub(super) os: String,
    pub(super) kernel: String,
    pub(super) arch: String,
    pub(super) cpu_model: String,
    pub(super) cpu_cores: u32,
    pub(super) ips: Vec<String>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub(super) cpu: f64,
    pub(super) memory: f64,
    pub(super) mem_used_kb: u64,
    pub(super) mem_total_kb: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) swap_used_kb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) swap_total_kb: Option<u64>,
    pub(super) disk: f64,
    pub(super) load: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) load5: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) load15: Option<f64>,
    pub(super) uptime: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) rx_bytes_per_sec: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tx_bytes_per_sec: Option<f64>,
    pub(super) disks: Vec<DiskUsage>,
    pub(super) processes: Vec<ProcessInfo>,
    pub(super) mem_processes: Vec<ProcessInfo>,
    pub(super) ports: Vec<PortInfo>,
}

impl Remote {
    pub(super) async fn exec_limited(&self, command: &str, max_bytes: usize) -> Result<String> {
        let ch = self
            .ssh
            .channel_open_session()
            .await
            .map_err(|_| "无法打开监控通道")?;
        ch.exec(true, command)
            .await
            .map_err(|_| "服务器不允许读取监控数据")?;
        let mut buffer = String::new();
        let n = ch
            .into_stream()
            .take((max_bytes + 1) as u64)
            .read_to_string(&mut buffer)
            .await
            .map_err(|_| "无法读取监控数据")?;
        if n > max_bytes {
            return Err("监控数据异常".into());
        }
        Ok(buffer)
    }

    pub(super) async fn sample(&self) -> Result<Metrics> {
        let prev = self.monitor_cache.lock().unwrap().clone();
        if let Some(prev) = prev.filter(|c| c.sampled_at.elapsed() <= DELTA_CACHE_TTL) {
            let include_slow = prev.slow_at.elapsed() >= SLOW_SECTION_TTL;
            let cmd = if include_slow {
                SAMPLE_FULL_NOSLEEP
            } else {
                SAMPLE_FAST
            };
            let buffer = self.exec_limited(cmd, 65_536).await?;
            if let Some((metrics, next_cache)) =
                parse_delta_sample(&buffer, &prev, include_slow, Instant::now())
            {
                *self.monitor_cache.lock().unwrap() = Some(next_cache);
                return Ok(metrics);
            }
        }
        let buffer = self.exec_limited(SAMPLE, 65_536).await?;
        let (metrics, cache) = parse_metrics_with_cache(&buffer, Instant::now())
            .ok_or_else(|| "监控需 Linux 的 /proc、df、grep 和 sleep，且用户有执行权限")?;
        *self.monitor_cache.lock().unwrap() = Some(cache);
        Ok(metrics)
    }

    pub(super) async fn system_info(&self) -> Result<SystemInfo> {
        let buffer = self.exec_limited(SYSINFO, 8_192).await?;
        Ok(parse_system_info(&buffer))
    }

    pub(super) async fn kill_process(&self, pid: u32, force: bool) -> Result<()> {
        if pid < 2 {
            return Err("禁止终止系统关键进程 (PID < 2)".into());
        }
        let sig = if force { "-KILL" } else { "-TERM" };
        let cmd = format!("kill {sig} {pid}");
        let ch = self
            .ssh
            .channel_open_session()
            .await
            .map_err(|_| "无法打开进程控制通道")?;
        ch.exec(true, cmd.as_bytes())
            .await
            .map_err(|_| "无法执行终止进程命令")?;
        let mut out = String::new();
        let _ = ch.into_stream().take(2048).read_to_string(&mut out).await;
        Ok(())
    }

    pub(super) async fn list_services(&self) -> Result<Vec<ServiceInfo>> {
        const CMD: &str =
            "systemctl list-units --type=service --all --no-pager --no-legend --plain 2>/dev/null | head -n 160";
        let buffer = self.exec_limited(CMD, 65_536).await?;
        let services = parse_services(&buffer);
        if services.is_empty() && buffer.trim().is_empty() {
            return Err("未检测到 systemd 服务或当前用户无权限查看".into());
        }
        Ok(services)
    }

    pub(super) async fn service_action(&self, unit: &str, action: &str) -> Result<String> {
        let unit = validate_service_unit(unit)?;
        if !matches!(action, "start" | "stop" | "restart" | "reload") {
            return Err("仅支持 start / stop / restart / reload 操作".into());
        }
        let cmd = format!(
            "(systemctl {action} -- '{unit}' 2>&1 || sudo -n systemctl {action} -- '{unit}' 2>&1) && echo @OK"
        );
        let out = self.exec_limited(&cmd, 8_192).await?;
        if out.lines().any(|l| l.trim() == "@OK") {
            Ok(format!("已对 {unit} 执行 {action}"))
        } else {
            let msg = out.trim();
            Err(if msg.is_empty() {
                format!("执行 systemctl {action} {unit} 失败，请检查权限")
            } else {
                msg.chars().take(240).collect()
            })
        }
    }
}

fn validate_service_unit(unit: &str) -> Result<&str> {
    let u = unit.trim();
    if u.is_empty()
        || u.len() > 128
        || u.starts_with('-')
        || !u
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '@' | ':' | '-'))
    {
        return Err("无效的 systemd 服务名".into());
    }
    Ok(u)
}

fn parse_services(text: &str) -> Vec<ServiceInfo> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(unit) = parts.next() else {
            continue;
        };
        if !unit.ends_with(".service") {
            continue;
        }
        let Some(load) = parts.next() else {
            continue;
        };
        let Some(active) = parts.next() else {
            continue;
        };
        let Some(sub) = parts.next() else {
            continue;
        };
        let description = parts.collect::<Vec<_>>().join(" ");
        out.push(ServiceInfo {
            unit: unit.to_owned(),
            load: load.to_owned(),
            active: active.to_owned(),
            sub: sub.to_owned(),
            description,
        });
        if out.len() >= 150 {
            break;
        }
    }
    out.sort_by(|a, b| {
        let rank = |s: &ServiceInfo| match s.active.as_str() {
            "failed" => 0,
            "active" => 1,
            _ => 2,
        };
        rank(a).cmp(&rank(b)).then_with(|| a.unit.cmp(&b.unit))
    });
    out
}

// Linux 的 guest、guest_nice 已计入 user、nice，只累计前八项。
fn cpu_ticks(line: &str) -> Option<(u64, u64)> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let mut total = 0_u64;
    let mut idle = 0;
    for index in 0..8 {
        let ticks = fields.next()?.parse::<u64>().ok()?;
        total = total.checked_add(ticks)?;
        if index == 3 || index == 4 {
            idle += ticks;
        }
    }
    Some((total, idle))
}
fn percent(total: u64, available: u64) -> Option<f64> {
    if total == 0 || available > total {
        return None;
    }
    Some(100.0 * (total - available) as f64 / total as f64)
}
fn first_number(line: &str) -> Option<f64> {
    let value = line.split_whitespace().next()?.parse::<f64>().ok()?;
    (value >= 0.0 && value.is_finite()).then_some(value)
}
fn parse_loads(line: &str) -> Option<(f64, Option<f64>, Option<f64>)> {
    let mut cols = line.split_whitespace();
    let l1 = cols.next()?.parse::<f64>().ok()?;
    if !(l1 >= 0.0 && l1.is_finite()) {
        return None;
    }
    let l5 = cols
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| *v >= 0.0 && v.is_finite());
    let l15 = cols
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| *v >= 0.0 && v.is_finite());
    Some((l1, l5, l15))
}

// 累加除回环网卡 lo 以外所有接口的收发字节数。无有效非回环接口时返回 None。
fn net_totals<'a>(lines: &mut impl Iterator<Item = &'a str>, end_marker: &str) -> Option<(u64, u64)> {
    let mut rx_total = 0_u64;
    let mut tx_total = 0_u64;
    let mut found = false;
    let mut closed = false;
    for line in lines.by_ref() {
        if line.trim() == end_marker {
            closed = true;
            break;
        }
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        if iface.trim() == "lo" {
            continue;
        }
        let mut cols = rest.split_whitespace();
        let Some(rx) = cols.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        let Some(tx) = cols.nth(7).and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        rx_total = rx_total.checked_add(rx)?;
        tx_total = tx_total.checked_add(tx)?;
        found = true;
    }
    (closed && found).then_some((rx_total, tx_total))
}

fn parse_swap(text: &str) -> (Option<u64>, Option<u64>) {
    let Some((_, rest)) = text.split_once("\n@SWAP\n") else {
        return (None, None);
    };
    let section = rest.split("\n@ENDSWAP").next().unwrap_or("");
    let mut total = None;
    let mut free = None;
    for line in section.lines() {
        if let Some(v) = line.strip_prefix("SwapTotal:") {
            total = v.split_whitespace().next().and_then(|s| s.parse::<u64>().ok());
        } else if let Some(v) = line.strip_prefix("SwapFree:") {
            free = v.split_whitespace().next().and_then(|s| s.parse::<u64>().ok());
        }
    }
    match (total, free) {
        (Some(t), Some(f)) if t > 0 && f <= t => (Some(t - f), Some(t)),
        _ => (None, None),
    }
}

fn parse_disks(text: &str) -> Vec<DiskUsage> {
    let Some((_, rest)) = text.split_once("\n@DISKS\n") else {
        return Vec::new();
    };
    let section = rest.split("\n@ENDDISKS").next().unwrap_or("");
    let mut out = Vec::new();
    let mut seen_mounts = std::collections::HashSet::new();
    for line in section.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 7 {
            continue;
        }
        let fs_type = cols[1];
        if matches!(
            fs_type,
            "tmpfs" | "devtmpfs" | "squashfs" | "overlay" | "efivarfs" | "proc" | "sysfs" | "cgroup" | "cgroup2"
        ) {
            continue;
        }
        let Ok(size_kb) = cols[2].parse::<u64>() else {
            continue;
        };
        let Ok(used_kb) = cols[3].parse::<u64>() else {
            continue;
        };
        if size_kb == 0 {
            continue;
        }
        let Some(used_pct) = cols[5]
            .strip_suffix('%')
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| (0.0..=100.0).contains(v))
        else {
            continue;
        };
        let mount = cols[6..].join(" ");
        if !mount.starts_with('/') || !seen_mounts.insert(mount.clone()) {
            continue;
        }
        out.push(DiskUsage {
            mount,
            fs_type: fs_type.to_owned(),
            size_kb,
            used_kb,
            used_pct,
        });
        if out.len() >= 8 {
            break;
        }
    }
    out
}

fn parse_processes_section(text: &str, start_marker: &str, end_marker: &str) -> Vec<ProcessInfo> {
    let Some((_, rest)) = text.split_once(start_marker) else {
        return Vec::new();
    };
    let section = rest.split(end_marker).next().unwrap_or("");
    let mut out = Vec::new();
    for line in section.lines().skip(1) {
        let mut cols = line.split_whitespace();
        let Some(pid) = cols.next().and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        let Some(user) = cols.next() else {
            continue;
        };
        let Some(cpu) = cols
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| *v >= 0.0 && v.is_finite())
        else {
            continue;
        };
        let Some(mem) = cols
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| *v >= 0.0 && v.is_finite())
        else {
            continue;
        };
        let command = cols.collect::<Vec<_>>().join(" ");
        if command.is_empty() {
            continue;
        }
        out.push(ProcessInfo {
            pid,
            user: user.to_owned(),
            cpu,
            mem,
            command,
        });
        if out.len() >= 8 {
            break;
        }
    }
    out
}

fn parse_processes(text: &str) -> Vec<ProcessInfo> {
    parse_processes_section(text, "\n@PROCS\n", "\n@ENDPROCS")
}

fn parse_mem_processes(text: &str) -> Vec<ProcessInfo> {
    parse_processes_section(text, "\n@PROCS_MEM\n", "\n@ENDPROCS_MEM")
}

fn parse_ports(text: &str) -> Vec<PortInfo> {
    let Some((_, rest)) = text.split_once("\n@PORTS\n") else {
        return Vec::new();
    };
    let section = rest.split("\n@ENDPORTS").next().unwrap_or("");
    let mut out = Vec::new();
    for line in section.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 {
            continue;
        }
        let proto = cols[0].to_ascii_lowercase();
        if !matches!(proto.as_str(), "tcp" | "udp" | "tcp6" | "udp6") {
            continue;
        }
        // ss -tulpn: Netid State Recv-Q Send-Q Local_Address:Port Peer_Address:Port Process
        // netstat -tulpn: Proto Recv-Q Send-Q Local_Address Foreign_Address State PID/Program
        let (address, process) = if cols.get(1).is_some_and(|s| *s == "LISTEN" || *s == "UNCONN") {
            let addr = cols.get(4).copied().unwrap_or("");
            let proc_raw = cols.get(6..).map(|s| s.join(" ")).unwrap_or_default();
            let cleaned = proc_raw
                .split('"')
                .nth(1)
                .map(str::to_owned)
                .unwrap_or_else(|| proc_raw.trim().to_owned());
            (addr, cleaned)
        } else {
            let addr = cols.get(3).copied().unwrap_or("");
            let proc_raw = cols.last().copied().unwrap_or("").to_owned();
            (addr, proc_raw)
        };
        if address.is_empty() {
            continue;
        }
        out.push(PortInfo {
            proto,
            address: address.to_owned(),
            process,
        });
        if out.len() >= 20 {
            break;
        }
    }
    out
}

fn parse_system_info(text: &str) -> SystemInfo {
    let mut info = SystemInfo {
        hostname: String::new(),
        os: String::new(),
        kernel: String::new(),
        arch: String::new(),
        cpu_model: String::new(),
        cpu_cores: 0,
        ips: Vec::new(),
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let val = v.trim();
        match k.trim() {
            "HOST" => info.hostname = val.to_owned(),
            "OS" => info.os = val.to_owned(),
            "KERNEL" => info.kernel = val.to_owned(),
            "ARCH" => info.arch = val.to_owned(),
            "CPU" => info.cpu_model = val.to_owned(),
            "CORES" => info.cpu_cores = val.parse().unwrap_or(0),
            "IPS" => {
                info.ips = val
                    .split_whitespace()
                    .filter(|ip| !ip.starts_with("127.") && *ip != "::1")
                    .take(4)
                    .map(str::to_owned)
                    .collect();
            }
            _ => (),
        }
    }
    info
}

#[cfg(test)]
fn parse_metrics(text: &str) -> Option<Metrics> {
    parse_metrics_with_cache(text, Instant::now()).map(|(m, _)| m)
}

fn parse_metrics_with_cache(text: &str, now: Instant) -> Option<(Metrics, MonitorCache)> {
    let mut lines = text.lines().skip_while(|line| !line.starts_with("cpu "));
    let (t0, i0) = cpu_ticks(lines.next()?)?;
    let total: u64 = lines
        .next()?
        .strip_prefix("MemTotal:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let available: u64 = lines
        .next()?
        .strip_prefix("MemAvailable:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let disk = lines
        .next()?
        .split_whitespace()
        .rev()
        .nth(1)?
        .strip_suffix('%')?
        .parse::<f64>()
        .ok()?;
    if !(0.0..=100.0).contains(&disk) {
        return None;
    }
    let (load, load5, load15) = parse_loads(lines.next()?)?;
    let uptime0 = first_number(lines.next()?)?;
    let next = lines.next()?;
    let (net0, cpu1_line) = if next.trim() == "@NET0" {
        let totals = net_totals(&mut lines, "@END0");
        (totals, lines.next()?)
    } else {
        (None, next)
    };
    let (t1, i1) = cpu_ticks(cpu1_line)?;
    let mut final_uptime = uptime0;
    let mut final_net = net0;
    let (rx_bytes_per_sec, tx_bytes_per_sec) = match (net0, lines.next()) {
        (Some((rx0, tx0)), Some(up_or_marker)) => {
            let (dt, marker) = if up_or_marker.trim() == "@NET1" {
                (0.25, Some(up_or_marker))
            } else {
                let u1_opt = first_number(up_or_marker);
                if let Some(u1) = u1_opt {
                    final_uptime = u1;
                }
                let dt = u1_opt
                    .map(|u1| u1 - uptime0)
                    .filter(|d| d.is_finite() && *d > 0.0)
                    .unwrap_or(0.25);
                (dt, lines.next())
            };
            if marker.map(str::trim) == Some("@NET1") {
                match net_totals(&mut lines, "@END1") {
                    Some((rx1, tx1)) if rx1 >= rx0 && tx1 >= tx0 => {
                        final_net = Some((rx1, tx1));
                        let rx = (rx1 - rx0) as f64 / dt;
                        let tx = (tx1 - tx0) as f64 / dt;
                        if rx.is_finite() && tx.is_finite() {
                            (Some(rx), Some(tx))
                        } else {
                            (None, None)
                        }
                    }
                    other => {
                        if other.is_some() {
                            final_net = other;
                        }
                        (None, None)
                    }
                }
            } else {
                (None, None)
            }
        }
        _ => (None, None),
    };
    let (swap_used_kb, swap_total_kb) = parse_swap(text);
    let disks = parse_disks(text);
    let processes = parse_processes(text);
    let mem_processes = parse_mem_processes(text);
    let ports = parse_ports(text);
    let cache = MonitorCache {
        cpu_ticks: (t1, i1),
        net: final_net,
        uptime: final_uptime,
        sampled_at: now,
        slow_at: now,
        disks: disks.clone(),
        ports: ports.clone(),
    };
    Some((
        Metrics {
            cpu: percent(t1.checked_sub(t0)?, i1.checked_sub(i0)?)?,
            memory: percent(total, available)?,
            mem_used_kb: total.checked_sub(available)?,
            mem_total_kb: total,
            swap_used_kb,
            swap_total_kb,
            disk,
            load,
            load5,
            load15,
            uptime: final_uptime as u64,
            rx_bytes_per_sec,
            tx_bytes_per_sec,
            disks,
            processes,
            mem_processes,
            ports,
        },
        cache,
    ))
}

fn parse_delta_sample(
    text: &str,
    prev: &MonitorCache,
    include_slow: bool,
    now: Instant,
) -> Option<(Metrics, MonitorCache)> {
    let mut lines = text.lines().skip_while(|line| !line.starts_with("cpu "));
    let (t1, i1) = cpu_ticks(lines.next()?)?;
    let total: u64 = lines
        .next()?
        .strip_prefix("MemTotal:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let available: u64 = lines
        .next()?
        .strip_prefix("MemAvailable:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let disk = lines
        .next()?
        .split_whitespace()
        .rev()
        .nth(1)?
        .strip_suffix('%')?
        .parse::<f64>()
        .ok()?;
    if !(0.0..=100.0).contains(&disk) {
        return None;
    }
    let (load, load5, load15) = parse_loads(lines.next()?)?;
    let uptime1 = first_number(lines.next()?)?;
    let net1 = if lines.next().map(str::trim) == Some("@NET0") {
        net_totals(&mut lines, "@END0")
    } else {
        None
    };

    let dt = uptime1 - prev.uptime;
    let dt = if dt.is_finite() && dt > 0.05 {
        dt
    } else {
        now.saturating_duration_since(prev.sampled_at).as_secs_f64().max(0.05)
    };
    let cpu = percent(t1.checked_sub(prev.cpu_ticks.0)?, i1.checked_sub(prev.cpu_ticks.1)?)?;
    let (rx_bytes_per_sec, tx_bytes_per_sec) = match (prev.net, net1) {
        (Some((rx0, tx0)), Some((rx1, tx1))) if rx1 >= rx0 && tx1 >= tx0 => {
            let rx = (rx1 - rx0) as f64 / dt;
            let tx = (tx1 - tx0) as f64 / dt;
            if rx.is_finite() && tx.is_finite() {
                (Some(rx), Some(tx))
            } else {
                (None, None)
            }
        }
        _ => (None, None),
    };
    let (swap_used_kb, swap_total_kb) = parse_swap(text);
    let (disks, ports, slow_at) = if include_slow {
        (parse_disks(text), parse_ports(text), now)
    } else {
        (prev.disks.clone(), prev.ports.clone(), prev.slow_at)
    };
    let processes = parse_processes(text);
    let mem_processes = parse_mem_processes(text);
    let cache = MonitorCache {
        cpu_ticks: (t1, i1),
        net: net1,
        uptime: uptime1,
        sampled_at: now,
        slow_at,
        disks: disks.clone(),
        ports: ports.clone(),
    };
    Some((
        Metrics {
            cpu,
            memory: percent(total, available)?,
            mem_used_kb: total.checked_sub(available)?,
            mem_total_kb: total,
            swap_used_kb,
            swap_total_kb,
            disk,
            load,
            load5,
            load15,
            uptime: uptime1 as u64,
            rx_bytes_per_sec,
            tx_bytes_per_sec,
            disks,
            processes,
            mem_processes,
            ports,
        },
        cache,
    ))
}

#[cfg(test)]
pub(super) const FIXTURE: &str = "cpu  100 0 0 100 0 0 0 0 500 0\n\
MemTotal: 4000 kB\n\
MemAvailable: 1000 kB\n\
/dev/test 2000 600 1400 30% /\n\
0.50 0.10 0.32 1/2 7\n\
321.50 14.9\n\
@NET0\n\
Inter-|   Receive                                                |  Transmit\n\
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n\
    lo: 1000000 100 0 0 0 0 0 0 1000000 100 0 0 0 0 0 0\n\
  eth0: 10000 10 0 0 0 0 0 0 20000 20 0 0 0 0 0 0\n\
  eth1:  5000  5 0 0 0 0 0 0  1000  1 0 0 0 0 0 0\n\
@END0\n\
cpu  120 0 0 175 5 0 0 0 600 0\n\
321.75 15.1\n\
@NET1\n\
Inter-|   Receive                                                |  Transmit\n\
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n\
    lo: 9999999 900 0 0 0 0 0 0 9999999 900 0 0 0 0 0 0\n\
  eth0: 42768 30 0 0 0 0 0 0 28192 25 0 0 0 0 0 0\n\
  eth1:  5000  5 0 0 0 0 0 0  3048  3 0 0 0 0 0 0\n\
@END1\n\
@SWAP\n\
SwapTotal: 2048 kB\n\
SwapFree: 1536 kB\n\
@ENDSWAP\n\
@DISKS\n\
/dev/sda1 ext4 104857600 31457280 73400320 30% /\n\
tmpfs tmpfs 102400 1024 101376 1% /run\n\
/dev/sdb1 xfs 209715200 104857600 104857600 50% /data\n\
@ENDDISKS\n\
@PROCS\n\
  PID USER     %CPU %MEM COMMAND\n\
 1024 www-data 12.5  3.1 nginx\n\
  512 root      2.0  1.4 sshd\n\
@ENDPROCS\n";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_linux_counters_and_excludes_loopback_network() {
        let value = parse_metrics(FIXTURE).unwrap();
        assert_eq!(
            (
                value.cpu,
                value.memory,
                value.mem_used_kb,
                value.mem_total_kb,
                value.swap_used_kb,
                value.swap_total_kb,
                value.disk,
            ),
            (20., 75., 3000, 4000, Some(512), Some(2048), 30.)
        );
        assert_eq!(
            (
                value.load,
                value.load5,
                value.load15,
                value.uptime,
                value.rx_bytes_per_sec,
                value.tx_bytes_per_sec,
            ),
            (
                0.5,
                Some(0.1),
                Some(0.32),
                321,
                Some(131_072.0),
                Some(40_960.0),
            )
        );
        assert_eq!(value.disks.len(), 2);
        assert_eq!(value.disks[0].mount, "/");
        assert_eq!(value.disks[1].mount, "/data");
        assert_eq!(value.processes.len(), 2);
        assert_eq!(value.processes[0].command, "nginx");
    }
    #[test]
    fn parses_system_info_and_skips_loopback_ips() {
        let info = parse_system_info(
            "HOST=web-01\nOS=Ubuntu 24.04.1 LTS\nKERNEL=Linux 6.8.0-45-generic\nARCH=x86_64\nCORES=8\nCPU=Intel Xeon Gold\nIPS=127.0.0.1 192.168.9.230 10.0.0.5\n",
        );
        assert_eq!(info.hostname, "web-01");
        assert_eq!(info.os, "Ubuntu 24.04.1 LTS");
        assert_eq!(info.cpu_cores, 8);
        assert_eq!(info.ips, vec!["192.168.9.230", "10.0.0.5"]);
    }
    #[test]
    fn degrades_gracefully_when_network_counters_are_absent_or_loopback_only() {
        let no_net = "cpu  100 0 0 100 0 0 0 0 500 0\nMemTotal: 4000 kB\nMemAvailable: 1000 kB\n/dev/test 2000 600 1400 30% /\n0.50 0.10 0.32 1/2 7\n321.54 14.9\n@NET0\n@END0\ncpu  120 0 0 175 5 0 0 0 600 0\n321.79 15.1\n@NET1\n@END1\n";
        let value = parse_metrics(no_net).unwrap();
        assert_eq!(value.cpu, 20.0);
        assert_eq!(value.rx_bytes_per_sec, None);
        assert_eq!(value.tx_bytes_per_sec, None);
        assert!(value.disks.is_empty());
        assert!(value.processes.is_empty());

        let lo_only: String = FIXTURE
            .lines()
            .filter(|line| !line.trim_start().starts_with("eth"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let value = parse_metrics(&lo_only).unwrap();
        assert_eq!(value.memory, 75.0);
        assert_eq!(value.rx_bytes_per_sec, None);
        assert_eq!(value.tx_bytes_per_sec, None);

        // Counter reset/wrap returns None for network without failing other metrics
        let wrapped = FIXTURE.replace("42768", "100");
        let value = parse_metrics(&wrapped).unwrap();
        assert_eq!(value.disk, 30.0);
        assert_eq!(value.rx_bytes_per_sec, None);
        assert_eq!(value.tx_bytes_per_sec, None);
    }
    #[test]
    fn parses_mem_processes_and_listening_ports() {
        let sample = format!(
            "{FIXTURE}@PROCS_MEM\n  PID USER %CPU %MEM COMMAND\n 2048 java 4.0 38.2 java\n@ENDPROCS_MEM\n@PORTS\nNetid State Recv-Q Send-Q Local Address:Port Peer Address:Port Process\ntcp LISTEN 0 511 0.0.0.0:80 0.0.0.0:* users:((\"nginx\",pid=1024,fd=6))\ntcp LISTEN 0 128 127.0.0.1:8080 0.0.0.0:* users:((\"java\",pid=2048,fd=9))\n@ENDPORTS\n"
        );
        let value = parse_metrics(&sample).unwrap();
        assert_eq!(value.mem_processes.len(), 1);
        assert_eq!(value.mem_processes[0].command, "java");
        assert_eq!(value.ports.len(), 2);
        assert_eq!(value.ports[0].address, "0.0.0.0:80");
        assert_eq!(value.ports[0].process, "nginx");
    }
    #[test]
    fn parses_systemd_services_and_validates_unit_names() {
        let sample = "\
ssh.service loaded active running OpenBSD Secure Shell server\n\
nginx.service loaded failed failed A high performance web server\n\
cron.service loaded inactive dead Regular background program processing daemon\n\
not-a-service loaded active mounted /boot\n";
        let list = parse_services(sample);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].unit, "nginx.service");
        assert_eq!(list[0].active, "failed");
        assert_eq!(list[1].unit, "ssh.service");
        assert_eq!(list[2].unit, "cron.service");
        assert!(validate_service_unit("nginx.service").is_ok());
        assert!(validate_service_unit("app@8080.service").is_ok());
        for bad in ["", "-bad.service", "nginx;rm -rf /", "a b.service"] {
            assert!(validate_service_unit(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn rejects_missing_nonfinite_and_invalid_samples() {
        for bad in [
            "".into(),
            FIXTURE.replace("0.50", "NaN"),
            FIXTURE.replace("30%", "130%"),
            FIXTURE.replace("4000", "0"),
            FIXTURE.replace("175", "1"),
        ] {
            assert!(parse_metrics(&bad).is_none());
        }
    }

    #[test]
    fn delta_sample_computes_zero_sleep_cpu_and_net_and_reuses_slow_sections() {
        let t0 = Instant::now();
        let (_, cache) = parse_metrics_with_cache(FIXTURE, t0).unwrap();
        // Next fast sample 2 seconds later without sleep or @DISKS/@PORTS
        let fast = "\
cpu  220 0 0 265 15 0 0 0 700 0\n\
MemTotal: 4000 kB\n\
MemAvailable: 1200 kB\n\
/dev/test 2000 600 1400 30% /\n\
0.40 0.20 0.10 1/2 8\n\
323.75 16.0\n\
@NET0\n\
Inter-|   Receive                                                |  Transmit\n\
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n\
  eth0: 57768 45 0 0 0 0 0 0 32240 40 0 0 0 0 0 0\n\
@END0\n";
        let (m, next_cache) = parse_delta_sample(fast, &cache, false, t0 + Duration::from_secs(2)).unwrap();
        // Delta ticks: total 500 - 300 = 200, idle (265+15) - (175+5) = 100 -> 50% CPU
        assert!((m.cpu - 50.0).abs() < 0.01, "cpu={}", m.cpu);
        // Delta net over 2.0s: rx (57768 - 47768)/2 = 5000 B/s, tx (32240 - 31240)/2 = 500 B/s
        assert!((m.rx_bytes_per_sec.unwrap() - 5000.0).abs() < 1.0);
        assert!((m.tx_bytes_per_sec.unwrap() - 500.0).abs() < 1.0);
        // Cached disks from previous full sample preserved when include_slow=false
        assert_eq!(m.disks.len(), cache.disks.len());
        assert_eq!(next_cache.cpu_ticks, (500, 280));
    }
}
