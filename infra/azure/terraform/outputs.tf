output "resource_group_name" {
  description = "Name of the BoundaryChessEngine research resource group."
  value       = azurerm_resource_group.infinite_chess_research.name
}

output "resource_group_id" {
  description = "Azure resource ID of the research resource group."
  value       = azurerm_resource_group.infinite_chess_research.id
}

output "resource_group_location" {
  description = "Azure region where resources are deployed."
  value       = azurerm_resource_group.infinite_chess_research.location
}
