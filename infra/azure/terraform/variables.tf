variable "azure_subscription_id" {
  description = "Azure subscription ID for BoundaryChessEngine research resources."
  type        = string
  sensitive   = false
}

variable "azure_tenant_id" {
  description = "Azure Entra tenant ID for authentication."
  type        = string
  sensitive   = false
}

variable "azure_client_id" {
  description = "Optional service principal client ID. If omitted, azurerm uses ambient credentials (e.g. Azure CLI login)."
  type        = string
  default     = null
  sensitive   = false
}

variable "azure_client_secret" {
  description = "Optional service principal client secret. Use ARM_CLIENT_SECRET or a local tfvars file instead of committing this value."
  type        = string
  default     = null
  sensitive   = true
}

variable "location" {
  description = "Azure region for resources."
  type        = string
  default     = "westeurope"
}

variable "resource_group_name" {
  description = "Name of the BoundaryChessEngine research resource group."
  type        = string
  default     = "rg-boundarychessengine-research-westeurope"
}

variable "environment" {
  description = "Environment tag segment."
  type        = string
  default     = "lab"
}
