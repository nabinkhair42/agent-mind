use super::*;
use crate::nearby::way;

fn net(text: &str) -> Net {
    Net { on: "Made up".into(), at: text.parse().unwrap() }
}

#[tokio::test]
async fn the_log_has_each_line_once_and_an_end() {
    let path = std::env::temp_dir().join(format!("agentmind-finding-{}.log", std::process::id()));
    let log = Log::new(&path);
    for i in 0..1000 {
        log.say("the same".into());
        log.say(format!("line {i}"));
    }
    let all = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!((all.lines().count(), all.matches("the same").count()), (300, 1));
    Log::default().say("no file".into());
}

#[test]
fn only_addresses_near_this_computer_are_asked() {
    let all = |nets: &[&str]| around(&nets.iter().map(|text| net(text)).collect::<Vec<_>>());
    let home = all(&["192.168.1.7/24"]);
    assert_eq!(
        (home.len(), home[0].to_string(), home[253].to_string()),
        (254, "192.168.1.1".into(), "192.168.1.254".into())
    );
    let large = all(&["10.4.7.9/8"]);
    assert!(large.len() == 254 && large.iter().all(|ip| ip.octets()[..3] == [10, 4, 7]));
    assert_eq!(all(&["192.168.1.9/29"]).len(), 6);
    assert!(all(&["8.8.8.8/24", "100.64.0.3/10"]).is_empty());
    // Two networks take turns.
    assert_eq!(all(&["192.168.1.7/24", "10.0.0.2/30"])[1].to_string(), "10.0.0.1");
}

#[test]
fn a_rule_of_the_firewall_counts_for_its_program_only() {
    let program = r"C:\Made Up\AgentMind.exe";
    let rule = |action: &str, protocol: &str, app: &str| {
        format!(r"v2.32|Action={action}|Active=TRUE|Dir=In|Protocol={protocol}|Profile=Public|App={app}|Name=x|")
    };
    let lets_in = |rules: &[String]| super::lets_in(rules, program);
    assert!(!lets_in(&[]) && !lets_in(&[rule("Allow", "17", r"C:\other.exe"), rule("Allow", "6", program)]));
    assert!(lets_in(&[rule("Allow", "17", r"c:\made up\agentmind.EXE"), rule("Block", "17", r"C:\other.exe")]));
    assert!(!lets_in(&[rule("Allow", "17", program), rule("Block", "17", program)]));
    assert!(!lets_in(&[rule("Allow", "17", program).replace("TRUE", "FALSE")]));
}

#[test]
fn only_a_hello_is_read() {
    assert!(
        read(b"").is_none()
            && read(MARK).is_none()
            && read(b"agentmind/hello/1 {}").is_none()
            && read(b"agentmind/hello/2 {}").is_none()
    );
}

/// One asks the other, and the answer is enough for both. The name and the key of nobody else are told.
#[tokio::test]
async fn one_question_makes_both_known_and_a_call_opens_the_way() {
    let here = async |_| vec![net("127.0.0.1/32")];
    let start = async |port: Option<u16>| {
        let endpoint = way().unwrap().clear_ip_transports().bind_addr("127.0.0.1:0").unwrap().bind().await.unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let at = socket.local_addr().unwrap().port();
        let ((tell, seen), (call, calling)) = (mpsc::channel(64), watch::channel(None));
        // Without a port it asks nobody, as behind a firewall that keeps everything in.
        let greeter = Greeter {
            endpoint: endpoint.clone(),
            name: "Made up".into(),
            socket,
            port: port.unwrap_or(9),
            calling,
            tell,
            log: Log::default(),
        };
        tokio::spawn(async move { greeter.run(here).await });
        (endpoint, at, seen, call)
    };
    let (ana, at, mut by_ana, _quiet) = start(None).await;
    let (ben, _, mut by_ben, call) = start(Some(at)).await;
    let sees = async |seen: &mut mpsc::Receiver<Seen>, other: &Endpoint| {
        let heard = async {
            loop {
                if let Seen::Heard(addr, name) = seen.recv().await.unwrap() {
                    assert_eq!((addr.id, name.as_str()), (other.id(), "Made up"));
                    assert_eq!(addr.ip_addrs().copied().collect::<Vec<_>>(), other.bound_sockets());
                    return;
                }
            }
        };
        timeout(Duration::from_secs(20), heard).await.unwrap();
    };
    sees(&mut by_ana, &ben).await;
    sees(&mut by_ben, &ana).await;
    call.send_replace(Some(ana.id()));
    let keep = tokio::spawn(async move { while by_ana.recv().await.is_some() {} });
    let other = tokio::spawn(async move { while by_ben.recv().await.is_some() {} });
    let opened = timeout(Duration::from_secs(20), ben.accept()).await.unwrap().unwrap();
    assert!(opened.await.is_err(), "nothing answers to it");
    keep.abort();
    other.abort();
}
