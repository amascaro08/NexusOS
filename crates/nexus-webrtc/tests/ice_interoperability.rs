//! Public ICE-agent regressions for late-opening NAT paths and older peer nomination.
//! No sockets, Xbox account, console, or external network are used.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::BytesMut;
use rtc::ice::attributes::{
    control::AttrControlled, priority::PriorityAttr, use_candidate::UseCandidateAttr,
};
use rtc::ice::candidate::{
    CandidateConfig, candidate_host::CandidateHostConfig, candidate_pair::CandidatePairState,
};
use rtc::ice::{Agent, AgentConfig};
use rtc::sansio::Protocol;
use rtc::shared::{TaggedBytesMut, TransportContext, TransportProtocol};
use rtc::stun::attributes::ATTR_USERNAME;
use rtc::stun::fingerprint::FINGERPRINT;
use rtc::stun::integrity::MessageIntegrity;
use rtc::stun::message::{BINDING_REQUEST, Message, Setter, TransactionId};
use rtc::stun::textattrs::Username;

const LOCAL: &str = "10.0.0.1:5000";
const REMOTE: &str = "10.0.0.2:6000";
const PASSWORD: &str = "local-password-for-nexus-ice-tests";

fn agent(now: Instant) -> Agent {
    let mut agent = Agent::new(
        now,
        Arc::new(AgentConfig {
            local_ufrag: "nexus".into(),
            local_pwd: PASSWORD.into(),
            check_interval: Duration::from_millis(20),
            max_binding_requests: Some(2),
            ..Default::default()
        }),
        rtc::crypto::default_provider().unwrap(),
    )
    .unwrap();
    for (address, local) in [(LOCAL, true), (REMOTE, false)] {
        let address: SocketAddr = address.parse().unwrap();
        let candidate = CandidateHostConfig {
            base_config: CandidateConfig {
                network: "udp".into(),
                address: address.ip().to_string(),
                port: address.port(),
                component: 1,
                ..Default::default()
            },
            ..Default::default()
        }
        .new_candidate_host()
        .unwrap();
        if local {
            agent.add_local_candidate(candidate).unwrap();
        } else {
            agent.add_remote_candidate(candidate).unwrap();
        }
    }
    agent
        .start_connectivity_checks(
            now,
            true,
            "console".into(),
            "remote-password-for-nexus-ice-tests".into(),
        )
        .unwrap();
    agent
}

fn request(nomination_without_role: bool, password: &str) -> Vec<u8> {
    let provider = rtc::crypto::default_provider().unwrap();
    let mut attributes: Vec<Box<dyn Setter>> = vec![
        Box::new(BINDING_REQUEST),
        Box::new(TransactionId::new()),
        Box::new(Username::new(ATTR_USERNAME, "nexus:console".into())),
        Box::new(PriorityAttr(1)),
    ];
    if nomination_without_role {
        attributes.push(Box::new(UseCandidateAttr));
    } else {
        attributes.push(Box::new(AttrControlled(1)));
    }
    attributes.push(Box::new(
        MessageIntegrity::new_short_term_integrity_with_provider(
            password.into(),
            provider.crypto(),
        ),
    ));
    attributes.push(Box::new(FINGERPRINT));
    let mut request = Message::new();
    request.build(&attributes).unwrap();
    request.raw
}

fn receive(agent: &mut Agent, now: Instant, packet: Vec<u8>) -> rtc::shared::error::Result<()> {
    agent.handle_read(TaggedBytesMut {
        now,
        transport: TransportContext {
            local_addr: LOCAL.parse().unwrap(),
            peer_addr: REMOTE.parse().unwrap(),
            ecn: None,
            transport_protocol: TransportProtocol::UDP,
        },
        message: BytesMut::from(packet.as_slice()),
    })
}

fn drain(agent: &mut Agent) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    while let Some(packet) = agent.poll_write() {
        packets.push(packet.message.to_vec());
    }
    packets
}

#[test]
fn authenticated_nomination_without_controlling_attribute_gets_an_answer() {
    let now = Instant::now();
    let mut agent = agent(now);
    drain(&mut agent);
    receive(&mut agent, now, request(true, PASSWORD))
        .expect("answer a valid older-peer check as Chromium does");
    assert!(
        agent.role(),
        "USE-CANDIDATE alone must not change our controlling role"
    );
    assert!(
        drain(&mut agent)
            .iter()
            .any(|p| p.starts_with(&[0x01, 0x01])),
        "send a Binding success response"
    );
}

#[test]
fn late_nat_check_reopens_a_failed_pair_and_triggers_a_fresh_check() {
    let started = Instant::now();
    let mut agent = agent(started);
    // Initial packets cannot pass the simulated NAT yet. Exhaust the pair's budget.
    for step in 0..=50 {
        agent
            .handle_timeout(started + Duration::from_millis(step * 20))
            .unwrap();
        drain(&mut agent);
    }
    let now = started + Duration::from_secs(1);
    assert_eq!(
        agent.get_candidate_pairs_stats(now)[0].state,
        CandidatePairState::Failed
    );
    receive(&mut agent, now, request(false, PASSWORD)).unwrap();
    assert_ne!(
        agent.get_candidate_pairs_stats(now)[0].state,
        CandidatePairState::Failed,
        "a late authenticated peer check opens this NAT path"
    );
    assert!(
        drain(&mut agent)
            .iter()
            .any(|p| p.starts_with(&[0x00, 0x01])),
        "trigger a new Binding request on the reopened path"
    );
}

#[test]
fn invalid_credentials_cannot_reopen_or_nominate_a_path() {
    let now = Instant::now();
    let mut agent = agent(now);
    drain(&mut agent);
    assert!(receive(&mut agent, now, request(true, "wrong-password")).is_err());
    assert!(drain(&mut agent).is_empty());
    assert!(agent.get_selected_candidate_pair().is_none());
}
