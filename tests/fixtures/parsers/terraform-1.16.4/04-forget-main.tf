terraform {
  backend "local" {}
}

variable "secret" {
  type      = string
  sensitive = true
  default   = "DUMMY-VALUE-NOT-A-SECRET"
}

resource "terraform_data" "updated" {
  input = "v2"
}

resource "terraform_data" "replaced" {
  input            = "same"
  triggers_replace = "t2"
}

removed {
  from = terraform_data.forgotten
  lifecycle {
    destroy = false
  }
}

resource "terraform_data" "sensitive" {
  input = var.secret
}

output "o" {
  value = terraform_data.updated.output
}
