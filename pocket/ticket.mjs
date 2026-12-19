export class Ticket {
  issue(id,key) {
    this.clear()
    this.current={id,key,expires:Date.now()+120000}
    this.timer=setTimeout(()=>this.clear(),120000)
  }
  clear() {
    clearTimeout(this.timer)
    this.current=null
  }
  redeem(id) {
    const ticket=this.current
    if(!ticket || ticket.id!==id) return null
    this.clear()
    return Date.now()<ticket.expires ? ticket.key : null
  }
}
