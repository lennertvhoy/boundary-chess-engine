# BoundaryChessEngine Azure Terraform Skeleton

This directory contains a Terraform skeleton for Azure resources used by BoundaryChessEngine research.

## Current state

The skeleton defines **only an Azure resource group**. All compute resources are commented out in `main.tf` and will not be created by `terraform apply`.

## Required tags

Every Azure resource created by this skeleton receives the following tags:

- `project = "BoundaryChessEngine"`
- `owner = "Lennert"`
- `purpose = "research-prototype"`
- `managed_by = "terraform"`
- `ttl = "short"`

## Authentication

Set environment variables:

```bash
export ARM_SUBSCRIPTION_ID="your-subscription-id"
export ARM_TENANT_ID="your-tenant-id"
export ARM_CLIENT_ID="your-client-id"
export ARM_CLIENT_SECRET="your-client-secret"
```

Or copy `terraform.tfvars.example` to `terraform.tfvars` and fill it in locally. `terraform.tfvars` is git-ignored and must never be committed.

## Usage

```bash
cd infra/azure/terraform
terraform init
terraform plan -out=plan.tfplan
# Review the plan carefully
terraform apply plan.tfplan
```

## Important constraints

- Do not run `terraform apply` without an explicit, budgeted justification.
- Keep monthly test spend below the EUR 10 budget warning threshold.
- Keep all secrets outside this repository.
- This skeleton is safe to keep in git because it contains no real credentials or secrets.
