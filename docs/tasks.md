# Task Queue, Checkpoints and Crash Recovery

## 1. Persistent Task Queue (`TaskQueue`)

ALR introduces the concept of a persistent agent that runs long-running asynchronous tasks:
* Task states: `Pending`, `Running`, `WaitingForApproval`, `WaitingForExternalEvent`, `Retrying`, `Completed`, `Failed`, `Escalated`, `Cancelled`.

## 2. Checkpoints and Interruption Recovery (`AgentCheckpoint`)

At every completed step of a task plan, the runtime persists the step index and its partial results:
* If the process is abruptly interrupted (process crash or server reboot), ALR loads the checkpoint on restart and resumes execution exactly from the interruption point, **never repeating external operations that were already confirmed**.