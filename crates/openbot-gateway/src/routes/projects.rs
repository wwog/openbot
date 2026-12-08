//! 项目 HTTP 处理器：创建/列表/查询/删除，删除前先解除 session 归属。
//! 只做参数校验和错误映射；持久化走 ProjectStore，内存目录更新走 Supervisor。
//! 不处理 session 创建逻辑（routes.rs）。

use super::*;

pub(super) async fn list_projects(
    State(state): State<GatewayState>,
) -> Result<Json<Vec<ProjectRecord>>, ApiError> {
    let projects = state
        .projects()?
        .list_projects()
        .await
        .map_err(map_record)?;
    Ok(Json(projects))
}

pub(super) async fn get_project(
    State(state): State<GatewayState>,
    Path(project_id): Path<String>,
) -> Result<Json<ProjectRecord>, ApiError> {
    let project_id = ProjectId::from_string(project_id);
    let project = state
        .projects()?
        .get_project(&project_id)
        .await
        .map_err(map_record)?
        .ok_or_else(|| ApiError::not_found(format!("项目 {project_id} 不存在")))?;
    Ok(Json(project))
}

pub(super) async fn create_project(
    State(state): State<GatewayState>,
    Json(request): Json<CreateProjectRequest>,
) -> Result<(StatusCode, Json<ProjectRecord>), ApiError> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("项目名不能为空", "输入项目名后重试"));
    }
    if name.chars().count() > MAX_PROJECT_NAME_CHARS {
        return Err(ApiError::bad_request(
            format!("项目名过长（上限 {MAX_PROJECT_NAME_CHARS} 字符）"),
            "缩短项目名后重试",
        ));
    }
    let root = request
        .root_path
        .unwrap_or_else(|| state.default_cwd.clone());
    let root = tokio::fs::canonicalize(&root)
        .await
        .map_err(|_| ApiError::bad_request("项目目录不存在或不可访问", "传入一个已存在的目录"))?;
    if !tokio::fs::metadata(&root)
        .await
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false)
    {
        return Err(ApiError::bad_request(
            "项目目录不是文件夹",
            "传入一个已存在的目录",
        ));
    }
    let now = now_ms();
    let project = ProjectRecord {
        id: ProjectId::generate(),
        name: name.to_owned(),
        root_path: root,
        memory_enabled: request.memory_enabled,
        created_at_ms: now,
        updated_at_ms: now,
    };
    state
        .projects()?
        .put_project(&project)
        .await
        .map_err(|error| match error {
            openbot_store::RecordError::Db(message)
                if message.to_ascii_lowercase().contains("unique") =>
            {
                ApiError::conflict("project_name_taken", "项目名已存在", "换一个项目名后重试")
            }
            other => map_record(other),
        })?;
    Ok((StatusCode::CREATED, Json(project)))
}

pub(super) async fn delete_project(
    State(state): State<GatewayState>,
    Path(project_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let project_id = ProjectId::from_string(project_id);
    state
        .projects()?
        .get_project(&project_id)
        .await
        .map_err(map_record)?
        .ok_or_else(|| ApiError::not_found(format!("项目 {project_id} 不存在")))?;
    // 先解除内存/记录归属，再删项目；会话保留为自由会话。
    state
        .supervisor
        .ask(DetachProject {
            project_id: project_id.clone(),
        })
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    state
        .projects()?
        .delete_project(&project_id)
        .await
        .map_err(map_record)?;
    Ok(StatusCode::NO_CONTENT)
}

/// 切换项目记忆开关；已运行会话在下一 turn 读取最新项目记录，无需重启。
pub(super) async fn set_project_memory(
    State(state): State<GatewayState>,
    Path(project_id): Path<String>,
    Json(request): Json<ProjectMemoryRequest>,
) -> Result<Json<ProjectRecord>, ApiError> {
    let project_id = ProjectId::from_string(project_id);
    let store = state.projects()?;
    let mut project = store
        .get_project(&project_id)
        .await
        .map_err(map_record)?
        .ok_or_else(|| ApiError::not_found(format!("项目 {project_id} 不存在")))?;
    if project.memory_enabled == request.enabled {
        return Ok(Json(project));
    }
    project.memory_enabled = request.enabled;
    project.updated_at_ms = now_ms();
    store.put_project(&project).await.map_err(map_record)?;
    Ok(Json(project))
}
