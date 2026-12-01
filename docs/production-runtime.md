# Experimental Production Runtime (ALR Daemon)

## 1. Continuous, Event-Driven Operation

In Phase 4, ALR can operate as a **continuous autonomous daemon**, receiving webhook events, enqueueing tasks in the `TaskQueue`, retrieving knowledge from Qdrant, executing skill plans with external connectors and auditing the results without constant operator intervention.

## 2. Graceful Shutdown

When receiving operating system termination signals (`SIGTERM` / `Ctrl+C`):
1. The runtime stops accepting new tasks.
2. It saves the current checkpoint of every running task.
3. It waits for drain and closes connections safely, guaranteeing transactional integrity in SQLite and Qdrant.