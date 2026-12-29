# AirScreen 开发交接

## 每次修改都要同步 GitHub

用户要求：完成代码、配置、测试或文档修改后，主动验证、提交并推送到 [yunyunhuaihuai/AirScreen](https://github.com/yunyunhuaihuai/AirScreen) 的 `main`，再核对远端提交。除非用户明确要求只做本地修改、暂缓提交或另走 PR，否则把同步作为任务的一部分。仅查看、讨论或没有文件变化时无需提交。

## 开始前先确认分支

```powershell
git status --short --branch
git remote -v
git branch -vv
git worktree list
git fetch origin main
git log -1 --oneline origin/main
```

确认 `origin` 的推送地址属于上述仓库。记录已有改动，保留用户及其他 agent 的工作。开始修改前，确认工作分支的历史来自公开仓库。

**原开发目录的本地 `main` 含有私人历史，与 GitHub 的 `main` 无共同祖先。** 此处的 `public-main` 才跟踪 `origin/main`。禁止从私人分支直接推送、合并私人历史、强推或推送所有分支。不要用 `reset --hard`、`clean` 或覆盖文件的方式清理已有工作。

- **从 GitHub 新克隆的仓库**：在跟踪 `origin/main` 的干净 `main` 上执行 `git merge --ff-only origin/main`，再开发。
- **原开发目录**：优先复用 `git worktree list` 中检出的 `public-main` 工作树。若尚未创建，在原目录运行以下命令。之后的开发、验证和提交都在公开工作树中进行。

```powershell
git worktree add .work/github-main public-main
Set-Location .work/github-main
git merge --ff-only origin/main
```

若任务针对原目录中的本地修改，先对比公开版本，只移植本次任务需要的文件或代码块。完成后把本次变更同步回用户实际使用的原目录，逐项核对，保留两边无关改动。若分支分叉或同一段代码已有其他修改，先检查差异，无法安全合并时说明冲突。

## 项目与验证

- `src/` 是 React 和 TypeScript 界面，`src-tauri/src/` 是 Rust 后端，`probe/` 用于显示配置测试。构建和使用说明见 [README](README.md)。
- 前端修改运行 `npm.cmd test` 和 `npm.cmd run build`，界面修改再运行 `node tests/render.mjs`。新工作树先执行 `npm.cmd ci`。
- Rust 或跨层修改优先运行 `.\scripts\build.ps1 -TestOnly`。需要 Apollo 时按 README 指定 `-ApolloDir`。界面回放使用模拟设备，不能代替真机串流验证。
- 仅修改文档时检查链接、命令和格式。根据改动选择验证范围，记录未能运行的检查。遇到测试失败先排查，避免推送已知损坏的版本。
- AirScreen 自有代码采用 GPL-3.0-only。保留 Apollo、Sunshine 和 SudoVDA 的署名。更换上游版本或打包内容时同步更新 [第三方声明](THIRD_PARTY_NOTICES.md)。
- 不提交本机路径、凭据、证书私钥、配对记录、运行配置、内部开发记录或构建产物。不要提交 `.work/`、`docs/superpowers/`、`core-bundle/`、`release/`、`data/`。源码同步不包含创建 Release 或上传安装包。

## 提交、推送与核验

只用 `git add -- <本次文件路径>` 或 `git add -p` 暂存本次改动。检查暂存区，确认没有夹带其他人的修改。以下命令在公开工作树执行，任一步失败就先排查原因。

```powershell
git diff --cached --check
git diff --cached
git commit -m "简要描述本次修改"
git fetch origin main
git merge-base --is-ancestor origin/main HEAD
if ($LASTEXITCODE -ne 0) { throw '请先检查远端新增提交和本地分支历史' }
git log --oneline origin/main..HEAD
git diff --stat origin/main..HEAD
```

确认待推送的每个提交都在本次任务范围内。远端有新提交时，先在公开工作树整合并重新验证，禁止强推。

```powershell
git -c push.followTags=false push origin HEAD:refs/heads/main
if ($LASTEXITCODE -ne 0) { throw '推送失败，请检查权限和远端状态' }
$local = git rev-parse HEAD
$remote = git ls-remote origin refs/heads/main
if (!$remote -or ($remote -split '\s+')[0] -ne $local) { throw '远端提交尚未核实' }
git status --short --branch
```

最终回复写明修改内容、验证结果和 GitHub 提交链接。若受权限、网络、分支保护或冲突阻挡，明确说明哪些步骤已完成、哪些尚未同步，并保留本地工作。
