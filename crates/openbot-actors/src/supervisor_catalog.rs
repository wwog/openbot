//! Supervisor 目录操作：会话重命名、项目删除后的归属解除。
//! 只改内存目录并异步回写记录；不负责项目 CRUD（网关/ProjectStore 负责）。
//! 记录写失败只记日志，内存目录已生效；重启后以记录为准。

use super::*;

impl Message<RenameSession> for SupervisorActor {
    type Reply = RenameSessionReply;

    async fn handle(
        &mut self,
        msg: RenameSession,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(info) = self.infos.get_mut(&msg.session_id) else {
            return RenameSessionReply {
                result: Err(SupervisorError::SessionNotFound(msg.session_id.clone())),
            };
        };
        info.name = msg.name.clone();
        let records = self.deps.records.clone();
        let session_id = msg.session_id.clone();
        let name = msg.name.clone();
        tokio::spawn(async move {
            match records.get(&session_id).await {
                Ok(Some(mut record)) => {
                    record.spec.name = name;
                    if let Err(error) = records.put(&record).await {
                        tracing::error!(session = %session_id, %error, "rename session record failed");
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(session = %session_id, %error, "load session record failed");
                }
            }
        });
        RenameSessionReply {
            result: Ok(info.clone()),
        }
    }
}

impl Message<DetachProject> for SupervisorActor {
    type Reply = usize;

    async fn handle(&mut self, msg: DetachProject, _ctx: &mut Context<Self, Self::Reply>) -> usize {
        let mut affected = Vec::new();
        for (session_id, info) in &mut self.infos {
            if info.project_id.as_ref() == Some(&msg.project_id) {
                info.project_id = None;
                affected.push(session_id.clone());
            }
        }
        let records = self.deps.records.clone();
        for session_id in &affected {
            let session_id = session_id.clone();
            let records = records.clone();
            tokio::spawn(async move {
                match records.get(&session_id).await {
                    Ok(Some(mut record)) => {
                        record.spec.project_id = None;
                        if let Err(error) = records.put(&record).await {
                            tracing::error!(session = %session_id, %error, "detach project record failed");
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::error!(session = %session_id, %error, "load session record failed");
                    }
                }
            });
        }
        affected.len()
    }
}
