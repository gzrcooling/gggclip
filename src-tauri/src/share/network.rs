use anyhow::{Context, Result};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, UdpSocket};

#[derive(Clone, Debug)]
pub(super) struct Network {
    pub name: String,
    pub ip: Ipv4Addr,
    pub mask: Ipv4Addr,
}

impl Network {
    pub fn contains(&self, peer: Ipv4Addr) -> bool {
        let mask = u32::from(self.mask);
        mask != 0 && u32::from(peer) & mask == u32::from(self.ip) & mask
    }
}

// UDP connect asks the kernel which source address it would use. It sends no packet.
fn primary() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(address) => Some(*address.ip()),
        _ => None,
    }
}

pub(super) fn current() -> Result<Network> {
    let preferred = primary();
    if_addrs::get_if_addrs()?
        .into_iter()
        .filter(|i| i.is_oper_up() && !i.is_loopback())
        .filter_map(|i| {
            let if_addrs::IfAddr::V4(net) = i.addr else {
                return None;
            };
            let name = i.name.to_ascii_lowercase();
            let tunnel = [
                "utun",
                "tun",
                "tap",
                "wg",
                "ppp",
                "ipsec",
                "awdl",
                "llw",
                "p2p",
                "tailscale",
                "wireguard",
                "zt",
            ]
            .iter()
            .any(|prefix| name.starts_with(prefix));
            if tunnel || net.ip.is_unspecified() || net.netmask.is_unspecified() {
                return None;
            }
            let physical = [
                "en",
                "eth",
                "wl",
                "wi-fi",
                "ethernet",
                "wlan",
                "以太网",
                "无线局域网",
            ]
            .iter()
            .any(|prefix| name.starts_with(prefix));
            let score = if Some(net.ip) == preferred {
                0
            } else if physical {
                1
            } else {
                return None;
            };
            Some((
                (score, net.ip.is_link_local()),
                Network {
                    name: i.name,
                    ip: net.ip,
                    mask: net.netmask,
                },
            ))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, net)| net)
        .context("找不到可用的局域网地址，请检查网络连接与本地网络权限。")
}

pub(super) fn bind(ip: Ipv4Addr, port: u16) -> Result<TcpListener> {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
    // Unix fixed ports may still have recently closed connections in TIME_WAIT.
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket
        .bind(&SocketAddr::from((ip, port)).into())
        .with_context(|| {
            if port == 0 {
                "无法启动文件共享，请检查本地网络权限。".to_owned()
            } else {
                format!("端口 {port} 不可用，请更换端口或使用自动分配。")
            }
        })?;
    socket.listen(64)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}
