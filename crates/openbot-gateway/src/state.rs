//! 网关共享状态：Supervisor 句柄、日志回放、事件总线、默认 Agent。
//! 不持有业务状态；所有命令转发给 actor。

use std::path::PathBuf;
use std::sync::Arc;

use kameo::actor::ActorRef;
use openbot_actors::bus::EventBus;
use openbot_actors::supervisor::SupervisorActor;
use openbot_core::AgentRef;
use openbot_store::SessionLog;

/// 网关状态；克隆成本低。
#[derive(Clone)]
pub struct GatewayState {
    pub supervisor: ActorRef<SupervisorActor>,
    pub log: Arc<dyn SessionLog>,
    pub bus: EventBus,
    pub default_agent: AgentRef,
    pub default_cwd: PathBuf,
    pub max_message_chars: usize,
}

impl GatewayState {
    #[must_use]
    pub fn new(
        supervisor: ActorRef<SupervisorActor>,
        log: Arc<dyn SessionLog>,
        bus: EventBus,
        default_agent: AgentRef,
        default_cwd: PathBuf,
    ) -> Self {
        Self {
            supervisor,
            log,
            bus,
            default_agent,
            default_cwd,
            max_message_chars: 200_000,
        }
    }
}
