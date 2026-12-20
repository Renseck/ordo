terraform {
  backend "local" {}
}

variable "secret" {
  type      = string
  sensitive = true
  default   = "DUMMY-VALUE-NOT-A-SECRET"
}

resource "terraform_data" "updated" {
  input = "v1"
}

resource "terraform_data" "replaced" {
  input            = "same"
  triggers_replace = "t1"
}

resource "terraform_data" "deleted" {
  input = "gone-later"
}

resource "terraform_data" "forgotten" {
  input = "kept-outside-state"
}

resource "terraform_data" "sensitive" {
  input = var.secret
}

output "o" {
  value = terraform_data.updated.output
}
