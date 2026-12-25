variable "vm_name" {
  type    = string
  default = "debian-12-x64-server-template"
}

variable "description" {
  type    = string
  default = "Made by the parity test"
}

variable "os" {
  type    = string
  default = "l26"
}

variable "vm_disk_size" {
  type    = string
  default = "20G"
}

source "proxmox-iso" "parity" {
  template_name = "${var.vm_name}"
  os            = "${var.os}"
}

build {
  sources = ["source.proxmox-iso.parity"]
}
