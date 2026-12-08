# Azure/Terraform Compute Plan — BoundaryChessEngine Research

## Scope

This document records the Azure connection context, tooling state, and a safe, budget-capped compute strategy for the BoundaryChessEngine Rust research layer. It accompanies the optional Terraform skeleton under `infra/azure/terraform/`.

**Status for this slice:** planning and skeleton only. No Azure resources were created, no `terraform apply` was run, and no billable usage remains after the session.

---

## 1. Prerequisites and Credentials

- `az` (Azure CLI) and `terraform` (>= 1.5) are required when running optional cloud sweeps.
- All subscription IDs, tenant IDs, and service principal credentials must be supplied via environment variables (`ARM_SUBSCRIPTION_ID`, `ARM_TENANT_ID`, `ARM_CLIENT_ID`, `ARM_CLIENT_SECRET`) or a local git-ignored `terraform.tfvars` file — never committed to this repository.

---

## 2. Guardrails and Cost Policy

| Setting | Default |
|---------|---------|
| Auth method | Ambient Azure CLI login, managed identity, or service principal via `ARM_*` env vars |
| Region | `westeurope` (configurable via `var.location`) |
| Monthly budget warning | EUR 10 |
| Default mode | Planning / read-only unless explicitly budgeted |

Guardrails:

- Default to read-only / planning operations.
- No resource creation without an explicit, budgeted justification.
- Required tags on every Azure object:
  - `project = "BoundaryChessEngine"`
  - `owner = "Lennert"`
  - `purpose = "research-prototype"`
  - `managed_by = "terraform"`
  - `ttl = "short"`

---

## 3. Why no Azure resources are created in this slice

The Rust analysis engine is currently **sub-second on local hardware**:

```text
Fixtures analyzed: 17
Total Rust benchmark time: 145.98ms
```

Running the full fixture suite costs less than one CPU core for a fraction of a second. The inspector, benchmarks, and stability reports all run interactively on the workstation. There is no workload large enough, long enough, or parallel enough to justify cloud spend right now.

Decision: keep Azure as a **future batch/scale option** and leave a Terraform skeleton ready, but do not provision anything today.

---

## 4. Safe resource strategy (target: under ~150 EUR/month)

If future experiments outgrow the local machine, the following resources fit under the home-control-plane budget warning of EUR 10 and a hard ceiling of ~150 EUR/month.

| Workload | Azure service | Sizing | Cost model | Why it fits |
|----------|---------------|--------|------------|-------------|
| Batch self-play / per-fixture parallelism | Low-priority Spot `Standard_D2as_v5` VMs (or similar) | 2–4 vCPU, 8 GiB, ephemeral OS | Spot / preemptible, run only during experiments | Cheapest compute for fault-tolerant Rust batch jobs; a lost VM simply reruns a fixture |
| Long-running trace storage | Azure Blob Storage (Cool tier) | ~10–100 GB | Pay-as-you-go, lifecycle policy to archive/delete old traces | Traces are small JSON; Cool tier keeps cost cents per month |
| Containerized experiment orchestration | Azure Container Instances (ACI) | 1 vCPU / 2 GiB per task | Per-second billing | Good for one-off experiment containers without managing a cluster |
| Shared state / job queue (future) | Azure Table Storage or Cosmos DB serverless | small | Serverless RU | Only if distributed runs need a central queue |
| Avoid for now | Azure Kubernetes Service, GPU VMs, managed ML, dedicated SQL | — | High baseline cost | Not justified until workload is proven to need them |

### Example monthly envelope

- **Spot batch VMs**: 4 VMs × ~EUR 0.015/hour × 50 hours = ~EUR 3.00
- **Blob Storage Cool**: 50 GB ≈ EUR 0.50
- **ACI ad-hoc tasks**: EUR 1–5
- **Total**: well under EUR 10/month for light research; can scale to ~EUR 150/month only for deliberate large-scale campaigns.

### Safety rules

1. Use `prevent_destroy = true` only on state storage, not on compute.
2. Tag every resource with the required tags.
3. Run `terraform plan` before any apply; require a second human review if monthly run-rate exceeds EUR 10.
4. Use Spot/low-priority VMs with retry logic in the runner.
5. Keep all secrets in the home-control-plane credential directory or Azure Key Vault; never commit them.

---

## 5. Terraform skeleton

A skeleton is provided under `infra/azure/terraform/`. It currently defines **only a resource group**; compute resources are left commented out so that `terraform apply` would create no billable compute.

### File structure

```text
infra/azure/terraform/
├── versions.tf                 # Terraform and provider version constraints
├── providers.tf                # azurerm provider, auth via variables/environment
├── variables.tf                # Input variables (subscription, tenant, naming)
├── main.tf                     # Resource group + commented compute templates
├── outputs.tf                  # Resource group name/ID/location
├── terraform.tfvars.example    # Example variables file (no secrets)
├── README.md                   # Skeleton usage notes
└── .gitignore                  # Exclude state, lock, credentials, and tfvars
```

### Authentication options

The provider is configured to accept credentials via variables. Authenticate through one of:

- `ARM_SUBSCRIPTION_ID`, `ARM_TENANT_ID`, `ARM_CLIENT_ID`, `ARM_CLIENT_SECRET` environment variables (recommended for CI/automation).
- A `terraform.tfvars` file kept outside the repo (never committed).
- Future migration to managed identity or certificate-backed service principal.

### Workflow

```bash
cd infra/azure/terraform
terraform init
terraform plan -out=plan.tfplan
# Review plan manually
terraform apply plan.tfplan
```

Run `terraform fmt -check`, `terraform init`, and `terraform validate` locally before creating any plan.

---

## 6. Future batch experiment ideas

The following are candidate workloads that could justify Azure compute once the local engine is mature:

1. **Large-window topology sweep** — analyze selected fixtures across radii 4–64 to study boundary-leak convergence.
2. **Generated-position self-play** — run millions of random legal positions through the containment scorer to find false positives.
3. **Tactical-risk falsifier search** — enumerate candidate moves and compare containment score rank vs. material-loss rank.
4. **Multi-fixture parallelism** — shard fixture analysis across Spot VMs to shorten regression test time.
5. **Trace corpus generation** — produce large JSON trace corpora for offline inspection/model training, stored in Cool Blob.
6. **Engine-vs-engine mini-tournament** — only after full legal move generation and a basic search are implemented; this is out of scope for the current foundation slice.

---

## 7. Explicit safety statement

- **No Azure resources were created during this session.**
- **No `terraform apply` was run.**
- **No subscription IDs, tenant IDs, client secrets, or `.tfvars` files containing secrets were committed.**
- **No billable Azure usage remains after this session.**

The Terraform skeleton is safe to keep in git: it contains only variable declarations, a resource group definition, and placeholder values.
